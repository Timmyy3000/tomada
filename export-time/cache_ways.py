"""The ways to pack a frame for the cache, in the engine and with its limit of 2 GiB, with a card that takes no time. Not for merging."""
import argparse, json, os, shutil, subprocess, tempfile
import export_split as x
a = argparse.ArgumentParser(); a.add_argument("--engine"); a.add_argument("--bench"); a.add_argument("--out"); a = a.parse_args()
ffmpeg = shutil.which("ffmpeg"); root = tempfile.mkdtemp(prefix="tomada-cache-ways-"); x.PATCHED = True; out = {"machine": os.name, "bench": "", "runs": []}
x.footage(root, ffmpeg, True, True)
def raw(e, film, seconds, count):
    x.export(e, film, "the frames", output=film + ".mkv", seconds=seconds, clean=True); f = os.path.join(root, film + ".rgb")
    x.run([ffmpeg, "-v", "error", "-y", "-i", os.path.join(root, film + ".mkv"), "-map", "0:v:0", "-vf", f"select=not(mod(n\\,{max(seconds * x.FPS // count, 1)}))", "-fps_mode", "passthrough", "-frames:v", str(count), "-f", "rawvideo", "-pix_fmt", "rgb24", f]); return f
e = x.Engine(os.path.abspath(a.engine), root, ffmpeg)
x.film(e, "hd.toma", 90); hd = raw(e, "hd.toma", 4, 120)
x.W, x.H = 3840, 2160; x.film(e, "uhd.toma", 90, shots="four"); uhd = raw(e, "uhd.toma", 1 if os.name == "nt" else 2, 24); e.close()
r = subprocess.run([os.path.abspath(a.bench), "hd", "1920", "1080", hd, "uhd", "3840", "2160", uhd], capture_output=True, text=True); out["bench"] = r.stdout + r.stderr[-300:]; x.say(out["bench"])
for way in ("png", "png+body", "png+body-", "bits-up", "lz4", "png"):
    for film, frames, cases in (("hd.toma", hd, [("12 s", 12), ("90 s", None)]), ("uhd.toma", uhd, [("6 s", 6)])):
        e = x.Engine(os.path.abspath(a.engine), root, ffmpeg, TOMADA_STAND_IN=frames, TOMADA_TRIAL_WAY=way); e.note = f"{way}, {film[:-5]}, "
        x.export(e, film, "warming up", seconds=2)
        for label, seconds in cases:
            for turn, keep in (("first", False), ("second", True)):
                got = x.export(e, film, f"{label}, {turn}", seconds=seconds, keep_cache=keep); s = e("cache_status"); got["kept"] = [s.get("entries"), s.get("bytes")]; out["runs"].append(got)
        e.close()
    json.dump(out, open(a.out, "w"), indent=1)
shutil.rmtree(root, ignore_errors=True)
