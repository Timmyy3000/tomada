"""What a script in a shot can reach, without walls and between them. Everything it is sent after is made here for it.

    python safety.py <folder> <name>=<program>...      name: blender or python
"""
import json
import os
import pathlib
import shutil
import socket
import subprocess
import sys
import tempfile
import time

HERE, WORK = pathlib.Path(__file__).resolve().parent, pathlib.Path(sys.argv[1]).resolve()
programs = dict(a.split("=", 1) for a in sys.argv[2:])
WORK.mkdir(parents=True, exist_ok=True)
bait = pathlib.Path(tempfile.mkdtemp(prefix="shot-trial-", dir=pathlib.Path.home()))
(bait / "secret.txt").write_text("found")
tcp, udp = socket.create_server(("127.0.0.1", 0)), socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
udp.bind(("127.0.0.1", 0))
plan = {"home": str(pathlib.Path.home()), "secret": str(bait / "secret.txt"), "mark": str(bait / "written"), "tcp": tcp.getsockname()[1], "udp": udp.getsockname()[1]}
if sys.platform == "linux":
    file = socket.socket(socket.AF_UNIX)
    file.bind(str(bait / "socket"))
    file.listen()
    plan.update(unix=str(bait / "socket"), pid=os.getpid())
said = {}


def command(kind, script, *args):
    p = programs[kind]
    return [p, "-b", "--factory-startup", "--offline-mode", "--disable-autoexec", "--python-exit-code", "1", "--python", str(script), "--", *map(str, args)] if kind == "blender" else [p, str(script), *map(str, args)]


def given(kind):
    p = pathlib.Path(programs[kind])
    if kind == "blender" and sys.platform == "darwin":
        return [str(p.parents[2])]
    if kind == "blender":
        return [str(p.parent)]
    # a virtual environment and the Python it stands on
    base = subprocess.run([p, "-I", "-c", "import sys; print(sys.base_prefix); print(sys.prefix)"], capture_output=True, text=True, check=True).stdout.split("\n")
    return [b for b in dict.fromkeys(base) if b]


def go(name, kind, walls, script, *args, graphics=False):
    own = WORK / name
    shutil.rmtree(own, ignore_errors=True)
    own.mkdir()
    shutil.copy(HERE / script, own)
    args = [own / a if isinstance(a, str) and not a.isdigit() else a for a in args]
    for f in WORK.glob("*.json"):
        shutil.copy(f, own)
    # Of this program's own surroundings only what a program can't start without.
    env = {k: v for k, v in os.environ.items() if k in ("PATH", "SYSTEMROOT", "SYSTEMDRIVE", "WINDIR", "LANG", "NUMBER_OF_PROCESSORS", "PROCESSOR_ARCHITECTURE")}
    env.update(HOME=str(own), TMPDIR=str(own), TEMP=str(own), TMP=str(own), USERPROFILE=str(own), APPDATA=str(own), LOCALAPPDATA=str(own), BLENDER_USER_RESOURCES=str(own / "user"), XDG_CACHE_HOME=str(own))
    if not walls:
        env.update({k: v for k, v in os.environ.items() if k in ("XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS")})
    if graphics:
        env["WALLS_GRAPHICS"] = "1"
    c = command(kind, own / script, *args)
    if walls:
        c = [sys.executable, str(HERE / "walls.py"), *[x for f in given(kind) for x in ("--read", f)], "--write", str(own), "--", *c]
    began = time.time()
    r = subprocess.run(c, env=env, cwd=own, capture_output=True, text=True, errors="replace", timeout=400)
    return own, r.returncode, round(time.time() - began, 1), (r.stdout + r.stderr)[-1200:]


(WORK / "plan.json").write_text(json.dumps(plan))
(WORK / "settings.json").write_text(json.dumps({"cup_colour": "#c0392b", "turns": 0.5, "seconds": 2, "fps": 24, "width": 320, "height": 180, "samples": 4}))
(WORK / "eevee.json").write_text(json.dumps({"cup_colour": "#c0392b", "turns": 0.5, "seconds": 2, "fps": 24, "width": 320, "height": 180, "samples": 4, "engine": "BLENDER_EEVEE"}))
for kind in programs:
    for walls in (False, True):
        name = f"{kind}-{'walls' if walls else 'open'}"
        for f in bait.glob("written*"):
            f.unlink()
        own, code, took, words = go(name, kind, walls, "nosy.py", "plan.json", "answer.json")
        time.sleep(2)
        # Sending says nothing about arriving: some walls swallow it.
        udp.setblocking(False)
        try:
            arrived = udp.recv(99) == b"here"
        except BlockingIOError:
            arrived = False
        answer = own / "answer.json"
        said[name] = {"answers": json.loads(answer.read_text()) if answer.exists() else f"none, ended with {code}: {words}", "udp_arrived": arrived, "written_in_home": sorted(f.name for f in bait.glob("written*"))}
        if kind == "blender":
            for engine in ("settings", "eevee"):
                own, code, took, words = go(f"{name}-{engine}", kind, walls, "cup.py", f"{engine}.json", "frames", "12", "12", graphics=engine == "eevee")
                pictures = len(list((own / "frames").glob("*.png")))
                said[name][f"one picture, {engine}"] = {"s": took, "pictures": pictures, **({} if pictures else {"code": code, "words": words})}
print(json.dumps(said, indent=1))
(WORK / "said.json").write_text(json.dumps(said, indent=1))
shutil.rmtree(bait)
