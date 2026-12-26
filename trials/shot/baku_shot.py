"""Baku behind the same three things as every tool: settings in, a folder of pictures out, an exit code.

    python baku_shot.py <ba> <source.js> <settings.json> <frames>
"""
import json
import pathlib
import sys

from baku import Ba

ba, source, settings, frames = sys.argv[1:]
S, frames = json.loads(pathlib.Path(settings).read_text()), pathlib.Path(frames)
b = Ba(ba, frames.parent / "b", walls=True)
drawn = b.own / "work" / "frames"
try:
    b("session.reset", "x", width=S["width"], height=S["height"], fps=S["fps"])
    b("script.run", "x", code=pathlib.Path(source).read_text(), params=S)
    b("render.sequence", "x", limit=1500, out_dir=str(drawn))
    frames.mkdir()
    for p in drawn.glob("frame_*.png"):
        p.rename(frames / p.name.removeprefix("frame_"))
finally:
    job = b.inside["x"][2] if "x" in b.inside else None
    if job:
        b("session.shutdown", "x")
        job.wait(20)
