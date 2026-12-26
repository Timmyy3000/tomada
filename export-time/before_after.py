"""Engines built with patch.py, in turns on one machine. Not for merging.
1. With a card that takes no time: a part and the whole of a film, exported once and again.
2. Drawn by software, on Linux: films three times as large as their cache, whose frames are alike, or plain at the end or
   the beginning, exported three times each. The frames are compared."""
import argparse, json, os, shutil, subprocess, tempfile
import export_split as x

a = argparse.ArgumentParser(); a.add_argument("--engine", action="append"); a.add_argument("--out"); a.add_argument("--part"); a = a.parse_args()
engines = [e.split("=", 1) for e in a.engine]; ffmpeg = shutil.which("ffmpeg"); root = tempfile.mkdtemp(prefix="tomada-before-after-"); x.PATCHED = True
out = {"machine": {"cores": os.cpu_count(), "system": os.name}, "runs": {n: [] for n, _ in engines}, "frames": {}}
save = lambda: json.dump(out, open(a.out, "w"), indent=1)
x.footage(root, ffmpeg, True, True)
x.run([ffmpeg, "-v", "error", "-f", "lavfi", "-i", f"color=0x203040:s={x.W}x{x.H}:r={x.FPS}:d=20", "-pix_fmt", "yuv420p", "-c:v", "libx264", "-g", "60", os.path.join(root, "card.mp4")])
e = x.Engine(os.path.abspath(engines[0][1]), root, ffmpeg)
x.film(e, "full.toma", 90); x.film(e, "4k.toma", 90, shots="four"); x.export(e, "full.toma", "the frames", output="lossless.mkv", seconds=4, clean=True)
SECONDS = 30
def mixed(name, plain):
    """Fifteen clips of two seconds with a slow zoom; those in `plain` show one colour."""
    e("project_create", project=name, width=x.W, height=x.H, frame_rate=x.FPS)
    media = [e("media_import", project=name, path=f)["hash"] for f in ("shot0.mp4", "shot1.mp4", "shot2.mp4", "card.mp4")]
    ops = []
    for i in range(SECONDS // 2):
        ops.append({"op": "add_clip", "id": f"c{i}", "media": media[3 if i in plain else i % 3], "stream": "video", "track": 0, "start": i * 2, "source_in": i * 7 % 17, "duration": 2})
        ops.append({"op": "set_keyframes", "clip": f"c{i}", "property": "scale", "keys": [{"at": 0, "value": 1.02}, {"at": 2, "value": 1.12}]})
    e("edit_apply", project=name, expected_revision=0, ops=ops)
films = {"alike": (), "plain at the end": range(10, 15), "plain at the start": range(0, 5)}
for name, plain in films.items(): mixed(f"{name}.toma", plain)
e.close()
raw = os.path.join(root, "stand-in.rgb"); x.run([ffmpeg, "-v", "error", "-i", os.path.join(root, "lossless.mkv"), "-map", "0:v:0", "-f", "rawvideo", "-pix_fmt", "rgb24", raw])

def turns(note, part, cases, **env):
    for turn in (1, 2):
        for name, path in engines if turn == 1 else engines[::-1]:
            e = x.Engine(os.path.abspath(path), root, ffmpeg, **env); e.note = note
            x.export(e, "full.toma", "warming up", seconds=2)
            for film, label, more in cases:
                out["runs"][name].append(x.export(e, film, f"{film[:-5]}, {label}, turn {turn}", **({} if "whole" in label else {"seconds": part}), **more))
            e.close(); save()

again = {"keep_cache": True}
if a.part == "instant": turns("instant card, ", 12, [("full.toma", ".mp4", {}), ("full.toma", ".mp4 again", again), ("full.toma", ".mp4 clean", {"clean": True}),
                            ("4k.toma", ".mp4", {}), ("4k.toma", ".mp4 again", again), ("4k.toma", ".mp4 clean", {"clean": True}),
                            ("full.toma", "whole film", {}), ("full.toma", "whole film again", again), ("full.toma", "whole film a third time", again)], TOMADA_STAND_IN=raw)
if a.part != "instant":
    engines = engines[1:]  # the cache is the same in the first two
    for film in [a.part]:
        # As large as a third of it: its frames are counted by an engine with room for all.
        e = x.Engine(os.path.abspath(engines[0][1]), root, ffmpeg); x.export(e, f"{film}.toma", "counted"); limit = e("cache_status")["bytes"] // 3; e.close()
        for turn in (1, 2):
            for name, path in engines if turn == 1 else engines[::-1]:
                e = x.Engine(os.path.abspath(path), root, ffmpeg, flags=["--cache-max-bytes", str(limit)]); e.note = "software, a third fits, "; e("cache_clear")
                for time in ("first", "second", "third"):
                    row = x.export(e, f"{film}.toma", f"{film}, {time} export, turn {turn}", keep_cache=True); out["runs"][name].append(row)
                    out["frames"].setdefault(film, []).append(row["frames_sha256"])
                e.close(); save()
        x.say(film, "every frame the same" if len(set(out["frames"][film])) == 1 else "FRAMES DIFFER")
shutil.rmtree(root, ignore_errors=True)
