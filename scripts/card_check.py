"""Try a build of the engine on a computer with a graphics card: how long exports take beside an older build, whether
the frames are the same, how much of the card's memory they take, and whether the card makes the colours of videos.

    python scripts/card_check.py --new tomada-mcp.exe --old older/tomada-mcp.exe --ffmpeg ffmpeg.exe --ffprobe ffprobe.exe

About 15 minutes. It makes its own films in a folder of its own (--work) and deletes them, and needs nothing but
Python. Without --old the new engine is held against itself with TOMADA_PLANES=0, where FFmpeg makes the colours.
When exports of one film differ, it looks for the part that does it: the files, a plain clip, a dissolve, a blur...

    python scripts/card_check.py --new tomada-mcp.exe --ffmpeg ffmpeg.exe --ffprobe ffprobe.exe --odd

About 30 minutes with --sizes 3840x2160 --seconds 10 --turns 6: why frames of a 4K film come out otherwise in some exports. Before any encoder. Which frames, when, how
far apart, and where in the picture; both pictures of the first and what lies between them are kept in --keep. Then each
part of the film alone, the same few frames again and again for 45 seconds, to see which one changes and when.

    python scripts/card_check.py --new tomada-mcp.exe --ffmpeg ffmpeg.exe --ffprobe ffprobe.exe --fast --film street.mp4

About 20 minutes with films of 20 seconds: only `fast` of render_range, against the usual export. Whether it is offered,
how long both take, how large the files are, how near they come to the film (PSNR, and VMAF where FFmpeg has it), and
that an export whose encoder is ended half-way is the usual file. --film: a film of your own to try, beside those made.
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
from fractions import Fraction
from pathlib import Path

ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
ap.add_argument("--new", required=True)
ap.add_argument("--old")
ap.add_argument("--ffmpeg", default="ffmpeg")
ap.add_argument("--ffprobe", default="ffprobe")
ap.add_argument("--work", help="a folder with 6 GB of room, with --fast 20 GB; default the temporary one")
ap.add_argument("--seconds", type=int, default=20, help="of each film")
ap.add_argument("--turns", type=int, default=2)
ap.add_argument("--sizes", default="1920x1080,3840x2160")
ap.add_argument("--fast", action="store_true", help="only the card's encoder, against the usual one")
ap.add_argument("--odd", action="store_true", help="only why frames of a film differ from export to export")
ap.add_argument("--keep", default="odd-frames", help="with --odd: a folder for the pictures")
ap.add_argument("--settings", action="store_true", help="with --fast: also other settings of the card's encoder, seven in all")
ap.add_argument("--film", action="append", default=[], help="with --fast: also this film, as it is")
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
        self.said, self.went, self.n = [], [], 0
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
            if reply.get("method") == "notifications/progress":
                self.went.append((time.time(), reply["params"]["progress"]))
        raise SystemExit("the engine ended:\n" + "\n".join(self.said[-20:]))

    def __call__(self, tool, **args):
        self.went = []
        r = self.rpc("tools/call", {"name": tool, "arguments": args, "_meta": {"progressToken": "p"}})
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


def near(made, film, size):
    """How near an export comes to the frames before encoding, and by VMAF also its worst hundredth: every third frame."""
    matrix = "bt709" if int(size.split("x")[1]) >= 720 else "smpte170m"
    # By their number and not by their time: Matroska rounds that to a millisecond, and a frame would meet the one before.
    pair = f"[0:v]settb=1/1000,setpts=N[a];[1:v]settb=1/1000,setpts=N,scale=out_color_matrix={matrix}:out_range=tv:flags=bicubic+accurate_rnd+full_chroma_inp,format=yuv420p[b];[a][b]"
    run = lambda graph, cwd=None: subprocess.run([FFMPEG, "-v", "info", "-i", str(WORK / made), "-i", str(WORK / film), "-lavfi", pair + graph, "-f", "null", "-"], capture_output=True, text=True, cwd=cwd)
    said = next((l.split("PSNR", 1)[1] for l in run("psnr").stderr.splitlines() if "PSNR" in l), "")
    psnr = {k: float(v) for k, v in (w.split(":") for w in said.split() if ":" in w)}
    # Where a path would need escaping, the name alone does.
    (WORK / "vmaf.json").unlink(missing_ok=True)
    run(f"libvmaf=log_fmt=json:log_path=vmaf.json:n_subsample=3:n_threads={max(1, (os.cpu_count() or 2) - 2)}", WORK)
    try:
        each = sorted(f["metrics"]["vmaf"] for f in json.loads((WORK / "vmaf.json").read_text())["frames"])
        worst = each[: max(1, len(each) // 100)]
        vmaf = (sum(each) / len(each), sum(worst) / len(worst))
    except (OSError, KeyError, ValueError):
        vmaf = None
    return psnr.get("average"), psnr.get("y"), vmaf


def end_encoder():
    """End the FFmpeg that encodes on the card for this folder, and no other. Whether there was one."""
    if os.name == "nt":
        find = f"Get-CimInstance Win32_Process -Filter \"Name like 'ffmpeg%'\" | Where-Object {{ $_.CommandLine -like '*h264_nvenc*' -and $_.CommandLine -like '*{WORK.name}*' -and $_.CommandLine -notlike '*lavfi*' }} | ForEach-Object {{ Stop-Process -Id $_.ProcessId -Force; 'ended' }}"
        return "ended" in subprocess.run(["powershell", "-NoProfile", "-Command", find], capture_output=True, text=True).stdout
    for p in Path("/proc").glob("[0-9]*"):
        try:
            said = (p / "cmdline").read_bytes().split(b"\0")
            if b"rawvideo" in said and any(b"h264_nvenc" in w for w in said) and any(WORK.name.encode() in w for w in said):
                os.kill(int(p.name), 9)
                return True
        except (OSError, IndexError):
            pass
    return False


# The card's encoder in other ways, for a file nearer in size at the same quality. The first is the engine's.
WAYS = {
    "cq 25, as it is": "-preset p4 -rc vbr -cq 25 -b:v 0",
    "cq 26": "-preset p4 -rc vbr -cq 26 -b:v 0",
    "cq 27": "-preset p4 -rc vbr -cq 27 -b:v 0",
    "looks ahead": "-preset p4 -rc vbr -cq 25 -b:v 0 -rc-lookahead 32",
    "B-frames as references": "-preset p4 -rc vbr -cq 25 -b:v 0 -rc-lookahead 32 -bf 3 -b_ref_mode middle",
    "slower, p6": "-preset p6 -rc vbr -cq 25 -b:v 0 -rc-lookahead 32 -bf 3 -b_ref_mode middle",
    "by movement": "-preset p4 -rc vbr -cq 25 -b:v 0 -rc-lookahead 32 -bf 3 -b_ref_mode middle -temporal-aq 1",
}


def settings(film, size, usual):
    """Each by FFmpeg alone, from the lossless file: size, quality, and the time beside that of the first."""
    matrix = "bt709" if int(size.split("x")[1]) >= 720 else "smpte170m"
    look = f"scale=out_color_matrix={matrix}:out_range=tv:flags=bicubic+accurate_rnd+full_chroma_inp,format=yuv420p"
    for what, how in WAYS.items():
        begun = time.time()
        made = ff("-i", WORK / film, "-an", "-vf", look, "-c:v", "h264_nvenc", *how.split(), "-pix_fmt", "yuv420p", WORK / "way.mp4")
        if made.returncode:
            print(f"    {what:24} not taken: {made.stderr.strip().splitlines()[0][:120] if made.stderr.strip() else made.returncode}")
            continue
        seconds, bytes = time.time() - begun, (WORK / "way.mp4").stat().st_size
        average, bright, vmaf = near("way.mp4", film, size)
        print(f"    {what:24} {bytes / 1e6:7.1f} MB, {100 * (bytes / usual - 1):+5.1f} % of the usual  PSNR {average} / {bright}  VMAF {f'{vmaf[0]:.2f}, {vmaf[1]:.2f}' if vmaf else 'none'}  {seconds:.1f} s", flush=True)


def fast(size, name):
    e = Engine(a.new)
    begun = time.time()
    check = e("fast_check", project=name)
    print(f"  offered: {check['works']} after {time.time() - begun:.1f} s {check.get('why', '')}", flush=True)
    made = {"usual": [], "fast": []}

    def one(way, out):
        with Memory() as memory:
            begun = time.time()
            r = e("render_range", project=name, output=out, overwrite=True, frame_hashes=True, clean=True, minutes=0, **({"fast": True} if way == "fast" else {}))
        return {**r, "frames": r["frame_hashes"], "took": time.time() - begun, "bytes": (WORK / out).stat().st_size, "memory": memory.over}

    if not check["works"]:
        r = one("fast", "fast.mp4")
        same = r["file_sha256"] == one("usual", "usual.mp4")["file_sha256"]
        print(f"  asked for all the same: fast {r['fast']}, the usual file: {same}; {[w for w in r['warnings'] if w.startswith('fast: ')]}")
        return e.close()
    for turn in range(a.turns):
        # Each first as often as the other: a laptop gets warm.
        for way in ("usual", "fast") if turn % 2 == 0 else ("fast", "usual"):
            made[way].append(one(way, f"{way}.mp4"))
    e("render_range", project=name, output="film.mkv", overwrite=True, minutes=0)
    took = {way: statistics.median(r["took"] for r in runs) for way, runs in made.items()}
    for way, runs in made.items():
        average, bright, vmaf = near(f"{way}.mp4", "film.mkv", size)
        worst = f"VMAF {vmaf[0]:.2f}, its worst hundredth {vmaf[1]:.2f}" if vmaf else "VMAF not measured, this FFmpeg has none"
        print(f"  {way:6} {took[way]:6.1f} s ({', '.join(format(r['took'], '.1f') for r in runs)})  {runs[-1]['bytes'] / 1e6:7.1f} MB  PSNR {average} / {bright}  {worst}  card memory {runs[-1]['memory']} MB more", flush=True)
    print(f"  fast takes {100 * (1 - took['fast'] / took['usual']):.0f} % less time, and its file is {100 * (made['fast'][-1]['bytes'] / made['usual'][-1]['bytes'] - 1):+.1f} %")
    runs = made["usual"] + made["fast"]
    print(f"  by the card every time: {all(r['fast'] for r in made['fast'])}; the same frames before encoding: {len({r['frames_sha256'] for r in runs}) == 1}")
    # The one that most agree with is the film; what another has instead is named.
    all_runs = [(f"{way} {n + 1}", r) for way in made for n, r in enumerate(made[way])]
    sums = [r["frames_sha256"] for _, r in all_runs]
    most = next(r for _, r in all_runs if r["frames_sha256"] == max(sums, key=sums.count))
    for which, r in all_runs:
        if frames := differ(most, r):
            print(f"    {which}: {len(frames)} of {len(r['frames'])} frames are others: {spans(frames)}")
    if a.settings:
        settings("film.mkv", size, runs[0]["bytes"])
    # Ended half-way: a second of film is encoded by then, and more is to come.
    hit = []

    def later():
        time.sleep(took["fast"] * 0.5)
        for _ in range(50):
            if end_encoder():
                return hit.append(True)
            time.sleep(0.1)

    thread = threading.Thread(target=later)
    thread.start()
    r = one("fast", "ended.mp4")
    thread.join()
    left = [p.name for p in WORK.iterdir() if p.name.endswith(".tmp")]
    print(f"  its encoder ended half-way: {bool(hit)}; then fast {r['fast']}, the usual file: {r['file_sha256'] == made['usual'][0]['file_sha256']}, {r['took']:.1f} s, left over: {left}; {[w for w in r['warnings'] if w.startswith('fast: ')]}", flush=True)
    e.close()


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


def frame_of(film, k):
    """Frame `k` of a lossless film, as it is."""
    return subprocess.run([FFMPEG, "-v", "error", "-i", str(WORK / film), "-vf", f"select=eq(n\\,{k})", "-frames:v", "1", "-pix_fmt", "rgb24", "-f", "rawvideo", "-"], capture_output=True).stdout


def kept(pixels, size, name):
    folder = Path(a.keep)
    folder.mkdir(parents=True, exist_ok=True)
    subprocess.run([FFMPEG, "-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", size, "-i", "-", str(folder / name)], input=pixels)
    return str(folder / name)


def apart(x, y, size):
    """How two pictures differ: how many pixels, by how much, and where."""
    w, h = map(int, size.split("x"))
    steps, box, count, between = {}, [w, h, 0, 0], 0, bytearray(len(x))
    for row in range(h):
        at = row * w * 3
        p, q = x[at : at + w * 3], y[at : at + w * 3]
        if p == q:
            continue
        for i in range(0, w * 3, 3):
            if p[i : i + 3] != q[i : i + 3]:
                step = max(abs(p[i + c] - q[i + c]) for c in range(3))
                steps[step] = steps.get(step, 0) + 1
                count += 1
                box = [min(box[0], i // 3), min(box[1], row), max(box[2], i // 3), max(box[3], row)]
                between[at + i : at + i + 3] = bytes(min(255, 60 * abs(p[i + c] - q[i + c])) for c in range(3))
    return count, steps, box, bytes(between)


def odd(size):
    w, h = map(int, size.split("x"))
    film = lambda exe, out: export_lossless(exe, "film.toma", out)
    print(f"  the film {a.turns} times, each by an engine of its own:", flush=True)
    first, shown = None, set()
    for turn in range(a.turns):
        r = film(a.new, f"run-{turn}.mkv")
        for line in r["said"]:
            if any(word in line for word in ("adapter:", "once more", "one frame on the card", "did not arrive", "stopped", "failure", "does not make the colours")):
                print(f"    run {turn + 1} says: {line}")
        if first is None:
            first = r
            print(f"    run 1: {len(r['frames'])} frames in {r['took']:.0f} s", flush=True)
            continue
        frames = differ(first, r)
        print(f"    run {turn + 1}: {r['took']:.0f} s, {f'{len(frames)} frames are others than in run 1: {spans(frames)}' if frames else 'the same as run 1'}")
        key = r["sum"]
        if frames and key not in shown and len(shown) < 3:
            shown.add(key)
            for r_, what in ((first, "run 1"), (r, f"run {turn + 1}")):
                print(f"      {what} was at frame {frames[0]} after {when(r_, frames[0]):.1f} s, at {frames[-1]} after {when(r_, frames[-1]):.1f} s")
            for n, k in enumerate(sorted({frames[0], frames[len(frames) // 2], frames[-1]})):
                x, y = frame_of("run-0.mkv", k), frame_of(f"run-{turn}.mkv", k)
                count, steps, box, between = apart(x, y, size)
                print(f"      frame {k}: {count} of {w * h} pixels ({100 * count / (w * h):.1f} %), by steps of 255: {dict(sorted(steps.items())[:12])}, within {box[0]},{box[1]} to {box[2]},{box[3]}")
                for m in (k - 1, k + 1):
                    if 0 <= m < len(r["frames"]):
                        near_, _, _, _ = apart(x, frame_of(f"run-{turn}.mkv", m), size)
                        print(f"        against frame {m} of run {turn + 1}: {near_} pixels")
                if n == 0:
                    stem = f"{size}-run{turn + 1}-frame{k}"
                    print("      kept:", kept(x, size, f"{stem}-a.png"), kept(y, size, f"{stem}-b.png"), kept(between, size, f"{stem}-between-60-times.png"))
        if turn:
            (WORK / f"run-{turn}.mkv").unlink()
    print("  each part alone, the same five frames again and again for 45 s in one engine:", flush=True)
    for part, ops in {**PARTS, "the whole film": whole}.items():
        project("part.toma", size, 4, ops)
        e, begun, was, changes, turns = Engine(a.new), time.time(), None, [], 0
        while time.time() - begun < 45:
            now = e("render_range", project="part.toma", output="still.mkv", overwrite=True, frame_hashes=True, clean=True, minutes=0, start=2, end="13/6")["frame_hashes"]
            turns += 1
            if was is not None and now != was[0]:
                old = was[1]
                changes.append(f"after {time.time() - begun:.1f} s, time {turns}")
                if len(changes) == 1:
                    k = next(i for i, (p, q) in enumerate(zip(was[0], now)) if p != q)
                    count, steps, box, _ = apart(old[k], frame_of("still.mkv", k), size)
                    changes[-1] += f" ({count} pixels, steps {dict(sorted(steps.items())[:8])}, within {box})"
            # The pictures of what it was, for when it changes.
            was = (now, was[1] if was and now == was[0] else [frame_of("still.mkv", i) for i in range(len(now))])
        e.close()
        print(f"    {part:26} {turns:3} times: {'always the same' if not changes else 'CHANGES ' + '; '.join(changes)}", flush=True)


def when(r, k):
    """Seconds from its beginning until about frame `k` was handed over."""
    want = 5 + 92 * k / len(r["frames"])
    return next((t for t, p in r["went"] if p >= want), r["took"] + r["begun"]) - r["begun"]


def export_lossless(exe, name, out):
    e = Engine(exe)
    begun = time.time()
    r = e("render_range", project=name, output=out, overwrite=True, frame_hashes=True, clean=True, minutes=0)
    e.close()
    return {"took": time.time() - begun, "begun": begun, "frames": r["frame_hashes"], "sum": r["frames_sha256"], "went": e.went, "said": e.said}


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
        if a.odd:
            print(f"\n{size}, {a.seconds} s", flush=True)
            odd(size)
            continue
        if a.fast:
            print(f"\n{size}, {a.seconds} s, {a.turns} times each, in turns", flush=True)
            fast(size, "film.toma")
            continue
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
    for n, own in enumerate(a.film if a.fast else []):
        shutil.copy(own, WORK / f"own-{n}{Path(own).suffix}")
        e = Engine(a.new)
        e("project_create", project=f"own-{n}.toma", width=16, height=16, frame_rate=30)
        media = e("media_import", project=f"own-{n}.toma", path=f"own-{n}{Path(own).suffix}")
        video = media["video"]
        (WORK / f"own-{n}.toma").unlink()
        e("project_create", project=f"own-{n}.toma", width=video["width"], height=video["height"], frame_rate=video["frame_rate"])
        media = e("media_import", project=f"own-{n}.toma", path=f"own-{n}{Path(own).suffix}")
        seconds = min(a.seconds, int(video["frames"] / float(Fraction(video["frame_rate"]))))
        e("edit_apply", project=f"own-{n}.toma", expected_revision=0, ops=[clip("a", media["hash"], 0, 0, seconds)])
        e.close()
        size = f"{video['width']}x{video['height']}"
        print(f"\nyour film {n + 1}, {size}, {seconds} s, {a.turns} times each, in turns", flush=True)
        fast(size, f"own-{n}.toma")
finally:
    shutil.rmtree(WORK, ignore_errors=True)
    print("\nThe films are deleted.")
