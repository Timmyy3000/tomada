#!/usr/bin/env python3
"""A small film with footage, words and sound, made with the engine inside the app: mac-film.py <Tomada.app> <folder>."""
import pathlib, shutil, subprocess, sys
REPO = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / "scripts"))
from engine_smoke import Engine
programs, folder = pathlib.Path(sys.argv[1]) / "Contents/MacOS", pathlib.Path(sys.argv[2]).expanduser()
folder.mkdir(parents=True)
import os
os.environ.update(TOMADA_FFMPEG=str(programs / "ffmpeg"), TOMADA_FFPROBE=str(programs / "ffprobe"))
subprocess.run([programs / "ffmpeg", "-v", "error", "-f", "lavfi", "-i", "testsrc2=size=1280x720:rate=30:duration=30", "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=30",
                "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest", folder / "clip.mp4"], check=True)
shutil.copy(REPO / "fixtures/fonts/Inter-Bold.otf", folder / "font.otf")
engine, P = Engine(programs / "tomada-mcp", folder), "First film.toma"
engine.call("project_create", project=P, width=1280, height=720, frame_rate=30)
media = engine.call("media_import", project=P, path="clip.mp4")["hash"]
font = engine.call("asset_import", project=P, path="font.otf", kind="font")["hash"]
engine.call("edit_apply", project=P, expected_revision=0, ops=[
    {"op": "add_clip", "id": "shot", "media": media, "stream": "video", "start": 0, "duration": 30},
    {"op": "add_clip", "id": "sound", "media": media, "stream": "audio", "start": 0, "duration": 30},
    {"op": "add_text", "id": "title", "text": "Made on a Mac", "font": font, "size_px": 110, "x": 640, "y": 400, "align": "center", "start": 1, "duration": 28}])
engine.call("render_png", project=P, output="by-the-engine.png", frame=90)
engine.close()
