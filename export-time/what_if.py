"""What an export would gain, tried with a card that takes no time: without the frame cache, without
x264, and with both; and what the decoder's own conversion to RGB costs. Not for merging."""
import argparse, json, os, shutil, subprocess, tempfile, time
import export_split as x

a = argparse.ArgumentParser(); a.add_argument("--engine"); a.add_argument("--out"); a = a.parse_args()
ffmpeg = shutil.which("ffmpeg"); root = tempfile.mkdtemp(prefix="tomada-what-if-"); x.PATCHED = True; out = {"runs": {"new": []}, "alone": {}, "machine": {"cores": os.cpu_count(), "system": os.name}}
x.footage(root, ffmpeg, True, True)
e = x.Engine(os.path.abspath(a.engine), root, ffmpeg)
x.film(e, "full.toma", 90); x.film(e, "4k.toma", 90, shots="four"); x.export(e, "full.toma", "the frames", output="lossless.mkv", seconds=4); e.close()
raw = os.path.join(root, "stand-in.rgb"); x.run([ffmpeg, "-v", "error", "-i", os.path.join(root, "lossless.mkv"), "-map", "0:v:0", "-f", "rawvideo", "-pix_fmt", "rgb24", raw])
kinds = [("", ffmpeg)]
if os.name != "nt":
    # The encoder does all but encode: it takes the frames, converts them and drops them.
    drop = os.path.join(root, "bin"); os.mkdir(drop)
    with open(os.path.join(drop, "ffmpeg"), "w") as f:
        f.write(f"""#!/usr/bin/env python3
import os, sys
a = sys.argv[1:]
if "libx264" in a:
    open(a[-1], "wb").write(b"nothing")
    i = a.index("-c:v"); a = a[:i] + ["-f", "null", "-"]
os.execv({ffmpeg!r}, [{ffmpeg!r}] + a)
"""); os.fchmod(f.fileno(), 0o755)
    os.symlink(os.path.join(os.path.dirname(ffmpeg), "ffprobe"), os.path.join(drop, "ffprobe")); kinds.append(("no x264, ", os.path.join(drop, "ffmpeg")))
def export(*args, **more):
    # What the encoder that drops everything leaves is no film, and is not written over.
    if os.path.exists(os.path.join(root, "out.mp4")): os.remove(os.path.join(root, "out.mp4"))
    return x.export(*args, **more)

for turn in (1, 2):
    for note, program in kinds:
        e = x.Engine(os.path.abspath(a.engine), root, program, TOMADA_STAND_IN=raw); e.note = note
        export(e, "full.toma", "warming up", seconds=3)
        for film in ("full.toma", "4k.toma"):
            for label, more in (("frame cache", {}), ("no frame cache", {"clean": True})): out["runs"]["new"].append(export(e, film, f"{film[:-5]}, {label}, turn {turn}", seconds=12, **more))
        e.close()
print("\nThe decoder alone:")
exact = "flags=accurate_rnd+full_chroma_int+bitexact"
for f, what in (("shot0.mp4", "1080p"), ("four0.mp4", "4K")):
    for name, look in (("to RGB, as the engine asks", f"scale={exact},format=rgb24"), ("to RGB, plain", "scale=flags=bilinear,format=rgb24"), ("left as YUV", "null"), ("made 1080p, to RGB", f"scale=1920:1080:{exact},format=rgb24"), ("made 1080p, left as YUV", "scale=1920:1080:flags=bilinear")):
        took = []
        for _ in range(2):
            began = time.perf_counter(); p = subprocess.Popen([ffmpeg, "-v", "error", "-i", os.path.join(root, f), "-map", "0:v:0", "-vf", look, "-frames:v", "300", "-f", "rawvideo", "-"], stdout=subprocess.PIPE)
            while p.stdout.read(1 << 22): pass
            p.wait(); took.append((time.perf_counter() - began) / 300 * 1000)
        out["alone"][f"{what} {name}"] = [round(t, 1) for t in took]; x.say(f"   {what} {name:<30}", out["alone"][f"{what} {name}"], "ms a frame")
json.dump(out, open(a.out, "w"), indent=1); shutil.rmtree(root, ignore_errors=True)
