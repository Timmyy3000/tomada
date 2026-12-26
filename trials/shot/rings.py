# /// script
# requires-python = "==3.13.*"
# dependencies = ["numpy==2.3.5", "pillow==12.0.0"]
# ///
"""Rings that breathe, on nothing: a small program such as an agent writes for one film. Same way in and out as cup.py."""
import json
import pathlib
import sys

import numpy as np
from PIL import Image

settings, folder, *some = sys.argv[1:]
S = json.load(open(settings, encoding="utf-8"))
out = pathlib.Path(folder)
out.mkdir(parents=True, exist_ok=True)
w, h, frames = S["width"], S["height"], round(S["seconds"] * S["fps"])
y, x = np.mgrid[0:h, 0:w]
far = np.hypot(x - w / 2, y - h / 2) / (h / 2)
rgb = [int(S["ring_colour"][i:i + 2], 16) for i in (1, 3, 5)]
first, last = map(int, some) if some else (0, frames - 1)
for n in range(first, last + 1):
    wave = 0.5 + 0.5 * np.cos(2 * np.pi * (far * S["rings"] - n / S["fps"]))
    alpha = np.clip(wave * 1.6 - 0.6, 0, 1) * np.clip((0.95 - far) * 12, 0, 1)
    picture = np.empty((h, w, 4), np.uint8)
    picture[..., :3], picture[..., 3] = rgb, np.round(alpha * 255)
    Image.fromarray(picture, "RGBA").save(out / f"{n:04}.png")
