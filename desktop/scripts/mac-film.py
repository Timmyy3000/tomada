#!/usr/bin/env python3
"""A small film with footage, words and sound, made with the engine inside the app. Its first shot runs at twice the speed.

    mac-film.py <Tomada.app> <new folder>
    mac-film.py <Tomada.app> <folder> --groups     # says how many clips are in which group, as the project has it
"""
import json, os, pathlib, shutil, subprocess, sys
REPO = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / "scripts"))
from engine_smoke import Engine
programs, folder = pathlib.Path(sys.argv[1]) / "Contents/MacOS", pathlib.Path(sys.argv[2]).expanduser()
os.environ.update(TOMADA_FFMPEG=str(programs / "ffmpeg"), TOMADA_FFPROBE=str(programs / "ffprobe"))
P = "First film.toma"
if sys.argv[3:] == ["--groups"]:
    engine = Engine(programs / "tomada-mcp", folder)
    clips = engine.call("project_status", project=P, detail="full")["state"]["timeline"]["clips"]
    engine.close()
    groups = [c.get("group") for c in clips]
    print(json.dumps({str(g): groups.count(g) for g in dict.fromkeys(groups)}))
    sys.exit()
folder.mkdir(parents=True)
subprocess.run([programs / "ffmpeg", "-v", "error", "-f", "lavfi", "-i", "testsrc2=size=1280x720:rate=30:duration=30", "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=30",
                "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest", folder / "clip.mp4"], check=True)
shutil.copy(REPO / "fixtures/fonts/Inter-Bold.otf", folder / "font.otf")
engine = Engine(programs / "tomada-mcp", folder)
engine.call("project_create", project=P, width=1280, height=720, frame_rate=30)
media = engine.call("media_import", project=P, path="clip.mp4")["hash"]
font = engine.call("asset_import", project=P, path="font.otf", kind="font")["hash"]
both = lambda name, start, duration: [{"op": "add_clip", "id": f"{name}-{stream}", "media": media, "stream": stream, "start": start, "duration": duration} for stream in ("video", "audio")]
# Twenty seconds of the clip in ten, then twenty as filmed.
engine.call("edit_apply", project=P, expected_revision=0, ops=[
    *both("fast", 0, 20), *({"op": "set_speed", "clip": f"fast-{s}", "speed": 2, **({"pitch": "follow"} if s == "audio" else {})} for s in ("video", "audio")),
    *both("shot", 10, 20),
    {"op": "add_text", "id": "title", "text": "Made on a Mac", "font": font, "size_px": 110, "x": 640, "y": 400, "align": "center", "start": 1, "duration": 28}])
engine.call("render_png", project=P, output="by-the-engine.png", frame=90)
engine.close()
