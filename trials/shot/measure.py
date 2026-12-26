"""What Blender costs on this computer: download, disk, start, first picture, final. Only for the trial."""
import hashlib
import json
import os
import pathlib
import platform
import shutil
import signal
import subprocess
import sys
import tarfile
import time
import urllib.request
import zipfile

HERE = pathlib.Path(__file__).resolve().parent
WORK = pathlib.Path(sys.argv[1]).resolve()
BASE = "https://download.blender.org/release/Blender5.2/"
BUILDS = {
    "Linux": ("blender-5.2.6-linux-x64.tar.xz", "cb46b4a3f2cb033e4a1813d024ca5b184bd8738194e5aca8e6d313cd8a4cde4e"),
    "Darwin": ("blender-5.2.6-macos-arm64.dmg", "443a85db32d012141f7420a656f6eea6199a93e29fa32d306de087bb4b48abde"),
    "Windows": ("blender-5.2.6-windows-x64.zip", "005457c5228eb777adadc3587a8d8eef864cac730b92001f6cffd1918c1f033e"),
}
said = {"system": platform.platform(), "machine": platform.machine(), "processors": os.cpu_count()}


def note(key, value):
    said[key] = value
    print(f"{key}: {value}", flush=True)


def timed(key, work):
    began = time.time()
    result = work()
    note(key, round(time.time() - began, 1))
    return result


name, sha = BUILDS[platform.system()]
WORK.mkdir(parents=True, exist_ok=True)
file, home = WORK / name, WORK / "blender"


def download():
    asked = urllib.request.Request(BASE + name, headers={"User-Agent": "shot-trial"})
    with urllib.request.urlopen(asked) as from_, open(file, "wb") as to:
        shutil.copyfileobj(from_, to, 1 << 20)


timed("download_s", download)
note("download_bytes", file.stat().st_size)
with open(file, "rb") as f:
    assert hashlib.file_digest(f, "sha256").hexdigest() == sha, "not the expected file"


def unpack():
    if name.endswith(".dmg"):
        disk = WORK / "disk"
        subprocess.run(["hdiutil", "attach", "-nobrowse", "-readonly", "-mountpoint", disk, file], check=True, stdout=subprocess.DEVNULL)
        shutil.copytree(disk / "Blender.app", home / "Blender.app", symlinks=True)
        subprocess.run(["hdiutil", "detach", disk], check=True, stdout=subprocess.DEVNULL)
    elif name.endswith(".zip"):
        with zipfile.ZipFile(file) as z:
            z.extractall(home)
    else:
        with tarfile.open(file) as t:
            t.extractall(home, filter="tar")


timed("unpack_s", unpack)
file.unlink()
note("disk_bytes", sum(p.stat().st_size for p in home.rglob("*") if p.is_file() and not p.is_symlink()))
blender = next(p for p in [home / "Blender.app/Contents/MacOS/Blender", *home.glob("*/blender.exe"), *home.glob("*/blender")] if p.is_file())
sizes = {}
for p in home.rglob("*"):
    if p.is_file() and not p.is_symlink():
        k = "/".join(p.relative_to(home).parts[1:5 if platform.system() != "Darwin" else 6][:4])
        sizes[k] = sizes.get(k, 0) + p.stat().st_size
note("largest", sorted(((round(v / 1e6), k) for k, v in sizes.items()), reverse=True)[:12])
env = {**os.environ, "BLENDER_USER_RESOURCES": str(WORK / "user")}
timed("first_start_s", lambda: subprocess.run([blender, "-b", "--factory-startup", "--python-expr", "pass"], env=env, check=True, stdout=subprocess.DEVNULL))
timed("second_start_s", lambda: subprocess.run([blender, "-b", "--factory-startup", "--python-expr", "pass"], env=env, check=True, stdout=subprocess.DEVNULL))

STANDARD = {"cup_colour": "#c0392b", "seconds": 2, "fps": 24, "turns": 0.5, "width": 960, "height": 540, "samples": 16}


def shot(key, some=(), limit=900, **changed):
    settings, folder = WORK / f"{key}.json", WORK / key
    settings.write_text(json.dumps({**STANDARD, **changed}))
    began = time.time()
    try:
        run = subprocess.run([blender, "-b", "--factory-startup", "--offline-mode", "--disable-autoexec", "--python-exit-code", "1", "--python", HERE / "cup.py", "--", settings, folder, *map(str, some)], env=env, capture_output=True, text=True, errors="replace", timeout=limit)
        code, text = run.returncode, run.stdout + run.stderr
    except subprocess.TimeoutExpired as e:
        code, text = "too long", str(e.stdout)
    made = sorted(folder.glob("*.png")) if folder.exists() else []
    note(key, {"s": round(time.time() - began, 1), "exit": code, "pictures": len(made)})
    if code or not made:
        print(text[-3000:], flush=True)
    return made


def drawn(png):
    data, at, out = png.read_bytes(), 8, b""
    while at < len(data):
        n, kind = int.from_bytes(data[at:at + 4], "big"), data[at + 4:at + 8]
        out += data[at + 8:at + 8 + n] if kind in (b"IHDR", b"IDAT") else b""
        at += n + 12
    return out


small = {"width": 320, "height": 180, "samples": 4}
shot("first_picture", (12, 12), **small)
one = shot("again", (12, 12), **small)
two = shot("again_2", (12, 12), **small)
# Blender writes the date and the time it took into each file, so the files always differ: compare what's drawn.
note("same_picture_twice", bool(one) and drawn(one[0]) == drawn(two[0]))
shot("preview_whole", **small)
shot("final_540p_16", limit=1500)
shot("one_1080p_64", (12, 12), width=1920, height=1080, samples=64)
shot("eevee_one_540p", (12, 12), engine="BLENDER_EEVEE", limit=300)

# Cancelling: how fast it goes, and what is left.
settings = WORK / "one_1080p_64.json"
job = subprocess.Popen([blender, "-b", "--factory-startup", "--python", HERE / "cup.py", "--", settings, WORK / "cancelled"], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
time.sleep(8)
began = time.time()
job.kill()
job.wait()
note("cancel", {"s": round(time.time() - began, 2), "pictures_left": len(list((WORK / "cancelled").glob("*.png")))})
(WORK / "said.json").write_text(json.dumps(said, indent=1))
