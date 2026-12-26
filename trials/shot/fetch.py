"""Fetch the Blender of BUILDS into a folder, check it, unpack it, print the program's path."""
import hashlib
import pathlib
import platform
import re
import shutil
import subprocess
import sys
import tarfile
import urllib.request
import zipfile

text = (pathlib.Path(__file__).parent / "measure.py").read_text()
name, sha = re.search(rf'"{platform.system()}": \("(\S+)", "(\w+)"\)', text).groups()
to = pathlib.Path(sys.argv[1]).resolve()
to.mkdir(parents=True)
file = to / name
asked = urllib.request.Request("https://download.blender.org/release/Blender5.2/" + name, headers={"User-Agent": "shot-trial"})
with urllib.request.urlopen(asked) as a, open(file, "wb") as b:
    shutil.copyfileobj(a, b, 1 << 20)
with open(file, "rb") as f:
    assert hashlib.file_digest(f, "sha256").hexdigest() == sha, "not the expected file"
if name.endswith(".dmg"):
    disk = to / "disk"
    subprocess.run(["hdiutil", "attach", "-nobrowse", "-readonly", "-mountpoint", disk, file], check=True, stdout=subprocess.DEVNULL)
    shutil.copytree(disk / "Blender.app", to / "Blender.app", symlinks=True)
    subprocess.run(["hdiutil", "detach", disk], check=True, stdout=subprocess.DEVNULL)
elif name.endswith(".zip"):
    zipfile.ZipFile(file).extractall(to)
else:
    tarfile.open(file).extractall(to, filter="tar")
file.unlink()
print(next(p for p in [to / "Blender.app/Contents/MacOS/Blender", *to.glob("*/blender.exe"), *to.glob("*/blender")] if p.is_file()).as_posix())
