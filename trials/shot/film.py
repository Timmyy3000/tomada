"""Two shots by two tools in one film: made, placed, one setting changed, swapped in place, undone. Prints what it took.

    python film.py <tomada-mcp> <blender> <uv> <folder>
"""
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import threading
import time

from make import Maker
from swap import differences, swap_ops
from tomada import Tomada

engine, blender, uv, folder = sys.argv[1:]
HERE, ROOT = pathlib.Path(__file__).resolve().parent, pathlib.Path(folder).resolve()
ROOT.mkdir(parents=True)
P, said = "film.toma", {}


def note(k, v):
    said[k] = v
    print(f"{k}: {v}", flush=True)


uv_env = {**os.environ, "UV_CACHE_DIR": str(ROOT.parent / "uv-cache"), "UV_PYTHON_INSTALL_DIR": str(ROOT.parent / "uv-python"), "UV_PYTHON_PREFERENCE": "only-managed", "UV_NO_CONFIG": "1"}


def python_for(script):
    """Its own Python with what the script names, ready packages only: fetched with a network, before anything of it runs."""
    subprocess.run([uv, "sync", "-q", "--no-build", "--script", script], env=uv_env, check=True)
    return pathlib.Path(subprocess.run([uv, "python", "find", "--script", script], env=uv_env, check=True, capture_output=True, text=True).stdout.strip())


began = time.time()
own_python = python_for(HERE / "rings.py")
note("python_and_packages_s", round(time.time() - began, 1))
tools = {
    "blender 5.2.6": lambda source, settings, frames: ([blender, "-b", "--factory-startup", "--offline-mode", "--disable-autoexec", "--python-exit-code", "1", "--python", source, "--", settings, frames], {}),
    "baku 0.7.5": lambda source, settings, frames: ([sys.executable, HERE / "baku_shot.py", blender, source, settings, frames], {}),
    "python 3.13": lambda source, settings, frames: ([own_python, source, settings, frames], {}),
}


def around(command, folders):
    if "baku_shot.py" in command[1]:
        return command  # it puts up the walls itself, round Blender's side
    work = str(folders[0])
    read = [str(pathlib.Path(blender).resolve().parent), str(own_python.parent.parent), str(ROOT.parent / "uv-python")]
    return [sys.executable, str(HERE / "walls.py"), *[x for f in read for x in ("--read", f)], "--write", work, "--", *command]


maker = Maker(ROOT / "shots", tools, around=around)
cup = {"tool": "blender 5.2.6", "source": HERE / "cup.py", "settings": {"cup_colour": "#c0392b", "turns": 0.5}, "seconds": 2, "fps": 24}
BAKU = pathlib.Path(blender).stem == "ba"
if BAKU:
    cup.update(tool="baku 0.7.5", source=HERE / "cup.js")
rings = {"tool": "python 3.13", "source": HERE / "rings.py", "settings": {"ring_colour": "#f4d35e", "rings": 5}, "seconds": 2, "fps": 24}

subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "gradients=size=960x540:rate=24:duration=6:seed=3:speed=0.02", "-f", "lavfi", "-i", "sine=frequency=330:duration=6", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", ROOT / "floor.mp4"], check=True)
t = Tomada(engine, ROOT)
t("project_create", project=P, width=960, height=540, frame_rate=24)
rev = 0


def bring(film):
    return t("media_import", project=P, path=str(film.relative_to(ROOT)))["hash"]


def edit(*ops):
    global rev
    r = t("edit_apply", project=P, expected_revision=rev, ops=list(ops))
    rev = r["revision"]
    return r


def state():
    return t("project_status", project=P, detail="full")["state"]


def picture(frame, name):
    t("render_png", project=P, frame=frame, output=f"{name}.png")
    return hashlib.sha256((ROOT / f"{name}.png").read_bytes()).hexdigest()


def replace(old, film):
    new, before = bring(film), state()
    ops = swap_ops(before, old, new)
    r = edit(*ops)
    return new, {"ops": len(ops), "engine_said": r.get("notes"), "not_as_before": differences(before, state(), old, new)}


floor = t("media_import", project=P, path="floor.mp4")["hash"]
film, took = maker.make(cup, "preview")
note("cup_preview_s", round(took, 1))
red = bring(film)
film, took = maker.make(rings, "preview")
note("rings_preview_s", round(took, 1))
ring = bring(film)
edit({"op": "add_clip", "id": "floor", "media": floor, "stream": "video", "track": 0, "start": 0, "source_in": 0, "duration": 6, "sound": True},
     {"op": "add_clip", "id": "rings", "media": ring, "stream": "video", "track": 1, "start": 1, "source_in": 0, "duration": 2},
     {"op": "add_clip", "id": "cup", "media": red, "stream": "video", "track": 2, "start": 1, "source_in": "1/4", "duration": "3/2"},
     {"op": "set_transform", "clip": "cup", "scale": 0.9, "x": 80},
     {"op": "add_effect", "clip": "cup", "id": "soft", "effect": "blur", "radius": 1},
     {"op": "set_keyframes", "clip": "cup", "property": "opacity", "keys": [{"at": 0, "value": 0}, {"at": "1/4", "value": 1, "ease": "smooth"}]})
picture(48, "1-preview")

for name, shot, old in (("cup", cup, red), ("rings", rings, ring)):
    film, took = maker.make(shot, "final")
    note(f"{name}_final_s", round(took, 1))
    new, how = replace(old, film)
    note(f"{name}_preview_to_final", how)
    red, ring = (new, ring) if name == "cup" else (red, new)
outside, inside = picture(12, "2-before-the-shot"), picture(48, "2-red")

blue_cup = {**cup, "settings": {**cup["settings"], "cup_colour": "#2463d6"}}
film, took = maker.make(blue_cup, "preview")
note("blue_preview_s", round(took, 1))
film, took = maker.make(blue_cup, "final")
note("blue_final_s", round(took, 1))
blue, how = replace(red, film)
note("red_to_blue", how)
note("frames_outside_the_shot_as_before", picture(12, "3-before-the-shot") == outside)
note("frame_in_the_shot_changed", picture(48, "3-blue") != inside)
note("rings_made_again", maker.make(rings, "final")[1] > 0)

began = time.time()
rev = t("edit_undo", project=P, expected_revision=rev)["revision"]
same = picture(48, "4-undone") == inside
note("undo", {"s": round(time.time() - began, 2), "same_picture": same, "red_made_again": maker.make(cup, "final")[1] > 0})
rev = t("edit_redo", project=P, expected_revision=rev)["revision"]
redone = picture(48, "5-redone")

# Longer: the clip can't take what the new film doesn't have, and has to be trimmed by hand.
short = {**blue_cup, "seconds": 1}
film, _ = maker.make(short, "preview")
try:
    replace(blue, film)
    note("shorter_shot", "taken")
except RuntimeError as e:
    note("shorter_shot", str(e)[:300])
broken = ROOT / "broken.py"
broken.write_text("throw new Error('no')" if BAKU else "raise SystemExit('no')")
try:
    maker.make({**cup, "source": broken}, "preview")
except RuntimeError as e:
    note("broken_source", str(e)[:120])
# Stopped half way: the film doesn't notice.
green = {**cup, "settings": {**cup["settings"], "cup_colour": "#2f9e58"}}
stop = threading.Timer(2, lambda: maker.stop())
stop.start()
began = time.time()
try:
    maker.make(green, "final")
    note("stopped", "was done before")
except RuntimeError as e:
    note("stopped", {"s_with_2_waited": round(time.time() - began, 1), "as": str(e)[:80]})
stop.cancel()
note("picture_after_that_as_before", picture(48, "6-after") == redone)
note("left_over", [p.name for p in (ROOT / "shots").iterdir() if p.suffix != ".mov"])
t("render_range", project=P, output="film.mp4")
note("kept_bytes", {p.name: p.stat().st_size for p in (ROOT / "shots").glob("*.mov")})
note("steps_in_history", rev)
t.end()
(ROOT / "said.json").write_text(json.dumps(said, indent=1))
