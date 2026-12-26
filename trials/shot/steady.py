"""How steady Baku is: one script and one scene through its versions, and the scene in plain Blender. Linux only.

    python steady.py <folder>
"""
import hashlib
import json
import pathlib
import shutil
import subprocess
import sys
import tarfile
import urllib.request

import baku
from baku import SMALL, Ba, drawn

to = pathlib.Path(sys.argv[1]).resolve()
to.mkdir(parents=True)
said = {}


def get(url, sha=None):
    with urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": "shot-trial"})) as a, open(to / "x", "wb") as b:
        shutil.copyfileobj(a, b, 1 << 20)
    with open(to / "x", "rb") as f:
        assert sha is None or hashlib.file_digest(f, "sha256").hexdigest() == sha, url
    return to / "x"


def difference(a, b):
    """Largest and mean difference of two pictures, 0 to 255."""
    raw = [subprocess.run(["ffmpeg", "-v", "error", "-i", p, "-f", "rawvideo", "-pix_fmt", "rgba", "-"], capture_output=True, check=True).stdout for p in (a, b)]
    d = [abs(x - y) for x, y in zip(*raw)]
    return {"most": max(d), "mean": round(sum(d) / len(d), 3)}


first = None
for version in ("0.7.5", "0.7.3", "0.7.0", "0.6.0", "0.5.0"):
    base = f"https://github.com/anomalyco/baku/releases/download/v{version}/"
    sums = dict(reversed(line.split()) for line in get(base + "SHA256SUMS").read_text().splitlines())
    name = next(n for n in sums if "linux-x64" in n)
    home = to / version
    home.mkdir()
    subprocess.run(["tar", "-xf", get(base + name, sums[name]), "-C", home, *(["--zstd"] if name.endswith("zst") else [])], check=True)
    ba = Ba(next(p for p in home.rglob("ba") if p.is_file()), to / f"o{version[2:]}")
    said[version] = found = {}
    try:
        ba("session.reset", width=320, height=180, fps=24)
        ba("script.run", code=(baku.HERE / "cup.js").read_text(), params=SMALL)
        ba("render.sequence", out_dir=str(to / f"script-{version}"), frame_start=12, frame_end=12)
        picture = to / f"script-{version}/frame_0012.png"
        if first is None:
            first = picture
            ba("session.save", path=str(to / "cup.blend"))
        found["script"] = {"same": drawn(picture) == drawn(first), **difference(picture, first)}
    except Exception as e:
        found["script"] = str(e)[:500]
    try:
        ba("session.open", path=str(to / "cup.blend"))
        ba("render.sequence", out_dir=str(to / f"scene-{version}"), frame_start=12, frame_end=12)
        found["scene"] = difference(to / f"scene-{version}/frame_0012.png", first)
    except Exception as e:
        found["scene"] = str(e)[:500]
    try:
        ba("session.shutdown")
    except Exception as e:
        found["shutdown"] = str(e)[:200]
    shutil.rmtree(home)

plain = to / "plain"
plain.mkdir()
sha = next(line.split()[0] for line in get("https://download.blender.org/release/Blender5.3/blender-5.3.1.sha256").read_text().splitlines() if "linux-x64" in line)
tarfile.open(get("https://download.blender.org/release/Blender5.3/blender-5.3.1-linux-x64.tar.xz", sha)).extractall(plain, filter="tar")
r = subprocess.run([next(plain.glob("*/blender")), "-b", "--factory-startup", to / "cup.blend", "-o", f"{to}/plain-####", "-f", "12"], capture_output=True, text=True, errors="replace")
said["plain Blender 5.3.1"] = difference(to / "plain-0012.png", first) if (to / "plain-0012.png").exists() else (r.stdout + r.stderr)[-600:]
print(json.dumps(said, indent=1))
(to / "said.json").write_text(json.dumps(said, indent=1))
