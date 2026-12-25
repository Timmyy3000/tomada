"""Two engines, built with patch.py, in turns on one machine: the same exports with a card that takes
no time, and a few drawn by software. Not for merging."""
import argparse, json, os, shutil, tempfile
import export_split as x

a = argparse.ArgumentParser(); a.add_argument("--engine", action="append"); a.add_argument("--out"); a = a.parse_args()
engines = [e.split("=", 1) for e in a.engine]; ffmpeg = shutil.which("ffmpeg"); root = tempfile.mkdtemp(prefix="tomada-before-after-"); x.PATCHED = True
out = {"machine": {"cores": os.cpu_count(), "system": os.name}, "runs": {n: [] for n, _ in engines}}
x.footage(root, ffmpeg, True, True)
e = x.Engine(os.path.abspath(engines[0][1]), root, ffmpeg)
x.film(e, "full.toma", 90); x.film(e, "4k.toma", 90, shots="four"); x.export(e, "full.toma", "the frames", output="lossless.mkv", seconds=4, clean=True); e.close()
raw = os.path.join(root, "stand-in.rgb"); x.run([ffmpeg, "-v", "error", "-i", os.path.join(root, "lossless.mkv"), "-map", "0:v:0", "-f", "rawvideo", "-pix_fmt", "rgb24", raw])

def turns(note, part, cases, **env):
    for turn in (1, 2):
        for name, path in engines if turn == 1 else engines[::-1]:
            e = x.Engine(os.path.abspath(path), root, ffmpeg, **env); e.note = note
            x.export(e, "full.toma", "warming up", seconds=2)
            for film, label, more in cases:
                out["runs"][name].append(x.export(e, film, f"{film[:-5]}, {label}, turn {turn}", **({} if "whole" in label else {"seconds": part}), **more))
            e.close(); json.dump(out, open(a.out, "w"), indent=1)

again = {"keep_cache": True}
turns("instant card, ", 12, [("full.toma", ".mp4", {}), ("full.toma", ".mp4 again", again), ("full.toma", ".mp4 clean", {"clean": True}), ("full.toma", ".mkv", {"output": "two.mkv"}),
                            ("4k.toma", ".mp4", {}), ("4k.toma", ".mp4 again", again), ("4k.toma", ".mp4 clean", {"clean": True}), ("full.toma", "whole film", {})], TOMADA_STAND_IN=raw)
turns("software, ", 3 if os.name == "nt" else 12, [("full.toma", ".mp4", {}), ("full.toma", ".mp4 again", again)])
shutil.rmtree(root, ignore_errors=True)
