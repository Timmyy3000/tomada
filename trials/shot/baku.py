"""Baku as a tool for a shot: fetched and checked by us, kept to folders of ours, measured, and tried for what it lets through.

    python baku.py fetch <folder>              prints the program's path
    python baku.py measure <ba> <folder>
    python baku.py safety <ba> <folder>
"""
import hashlib
import json
import os
import pathlib
import platform
import secrets
import shutil
import socket
import subprocess
import sys
import tarfile
import tempfile
import threading
import time
import urllib.request
import zipfile

HERE = pathlib.Path(__file__).resolve().parent
VERSION = "0.7.5"
BASE = f"https://github.com/anomalyco/baku/releases/download/v{VERSION}/"
BUILDS = {
    "Linux": ("linux-x64.tar.zst", "6fb277ebde27c2454645a63e68ce93a7a7e7de82766e4c98cf35bc5a19a32ac5"),
    "Darwin": ("darwin-arm64.tar.xz", "6d278515793cb5ca39c594d6fa61fb11cb85b132c10b142ef58158d70b4552af"),
    "Windows": ("windows-x64.zip", "5ba52a8a5041d400f8104ee8016b9dfbb62ca7b00f9590cdb21ac80a3394b6b0"),
}
KEY = "MCowBQYDK2VwAyEAAt8jJobLcHiZpA1WliDab0u/OZu5Zi4y8ojh+4AwpPs="  # .github/release/signing.pub at v0.7.5
said = {"system": platform.platform(), "processors": os.cpu_count()}


def note(k, v):
    said[k] = v
    print(f"{k}: {json.dumps(v)}", file=sys.stderr, flush=True)


def fetch(to):
    to.mkdir(parents=True)
    end, sha = BUILDS[platform.system()]
    name = f"baku-{VERSION}-{end}"
    began = time.time()
    for f in ("SHA256SUMS", "SHA256SUMS.sig", name):
        with urllib.request.urlopen(urllib.request.Request(BASE + f, headers={"User-Agent": "shot-trial"})) as a, open(to / f, "wb") as b:
            shutil.copyfileobj(a, b, 1 << 20)
    note("download_s", round(time.time() - began, 1))
    note("download_bytes", (to / name).stat().st_size)
    with open(to / name, "rb") as f:
        assert hashlib.file_digest(f, "sha256").hexdigest() == sha, "not the pinned file"
    assert f"{sha}  {name}" in (to / "SHA256SUMS").read_text().replace(" *", "  "), "their list says otherwise"
    (to / "key.pem").write_text(f"-----BEGIN PUBLIC KEY-----\n{KEY}\n-----END PUBLIC KEY-----\n")
    openssl = next((p for p in ("/opt/homebrew/opt/openssl@3/bin/openssl", shutil.which("openssl")) if p and os.path.exists(p)), None)
    r = subprocess.run([openssl, "pkeyutl", "-verify", "-pubin", "-inkey", to / "key.pem", "-rawin", "-in", to / "SHA256SUMS", "-sigfile", to / "SHA256SUMS.sig"], capture_output=True, text=True)
    note("signature", (r.stdout + r.stderr).strip()[:200])
    began = time.time()
    if name.endswith(".zip"):
        zipfile.ZipFile(to / name).extractall(to)
    elif name.endswith(".xz"):
        tarfile.open(to / name).extractall(to, filter="tar")
    else:
        subprocess.run(["tar", "--zstd", "-xf", to / name, "-C", to], check=True)
    note("unpack_s", round(time.time() - began, 1))
    (to / name).unlink()
    files = [p for p in to.rglob("*") if p.is_file() and not p.is_symlink()]
    note("disk_bytes", sum(p.stat().st_size for p in files))
    note("largest", sorted(((round(p.stat().st_size / 1e6), str(p.relative_to(to))) for p in files), reverse=True)[:6])
    note("python_in_it", sorted(str(p.relative_to(to)) for p in files if "python" in p.name.lower() or p.suffix == ".py")[:9])
    note("licences_in_it", sorted(str(p.relative_to(to)) for p in files if "licen" in str(p).lower() or "copying" in p.name.lower())[:9])
    (to / "fetched.json").write_text(json.dumps(said, indent=1))
    print(min((p for p in files if p.name in ("ba", "ba.exe")), key=lambda p: len(p.parts)).as_posix())


class Ba:
    """One Baku of ours: its folders, its settings, nothing of the person's."""

    def __init__(self, ba, own, walls=False, gpu=False, **more):
        self.ba, self.own, self.walls = pathlib.Path(ba).resolve(), pathlib.Path(own).resolve(), walls
        self.inside = {}
        for f in ("home", "run", "cache", "work"):
            (self.own / f).mkdir(parents=True, exist_ok=True)
        (self.own / "config.json").write_text(json.dumps({"farm": False, "tasks": False}))
        home = str(self.own / "home")
        self.env = {k: v for k, v in os.environ.items() if k in ("PATH", "SYSTEMROOT", "SYSTEMDRIVE", "WINDIR", "NUMBER_OF_PROCESSORS", "PROCESSOR_ARCHITECTURE", "COMSPEC")}
        self.env.update(HOME=home, USERPROFILE=home, APPDATA=home, LOCALAPPDATA=home, TMPDIR=str(self.own / "work"), TEMP=str(self.own / "work"), TMP=str(self.own / "work"),
                        BAKU_RUNTIME_DIR=str(self.own / "run"), BAKU_CACHE_DIR=str(self.own / "cache"), BAKU_STATE_DIR=str(self.own / "run"), BAKU_CONFIG=str(self.own / "config.json"),
                        BAKU_NO_DEFAULT_EXTENSIONS="1", BA_OFFLINE="1", WALLS_SOCKETS="1", BAKU_GPU="1" if gpu else "0", **more)

    def start(self, session):
        """Between walls we start Blender's side ourselves; what asks it for things stays outside, and only we hold its word."""
        if session in self.inside:
            return
        daemon = self.ba.with_name("ba-daemon" + self.ba.suffix)
        sock, word = self.own / "run" / f"{session}.sock", secrets.token_hex(24)
        env = {**self.env, "BAKU_TOKEN": word}
        words = open(self.own / f"{session}.log", "wb")
        job = subprocess.Popen([sys.executable, str(HERE / "walls.py"), "--read", str(self.ba.parent if sys.platform == "win32" else self.ba.parents[1]), *(["--read", str(self.ba.parents[1])] if sys.platform == "win32" else []), "--write", str(self.own), "--",
                                str(daemon), "--session", session, "--socket", str(sock), "--no-idle", "--no-default-extensions", "--no-gpu"], env=env, cwd=self.own / "work", stdin=subprocess.DEVNULL, stdout=words, stderr=words)
        began = time.time()
        while not sock.exists() and job.poll() is None and time.time() - began < 40:
            time.sleep(0.05)
        self.inside[session] = (sock, word, job)
        if not sock.exists():
            raise RuntimeError(f"no answer from between the walls, code {job.poll()}: {(self.own / f'{session}.log').read_text(errors='replace')[-900:]}")

    def raw(self, *a, limit=900):
        return subprocess.run([str(self.ba), *map(str, a)], env=self.env, cwd=self.own / "work", capture_output=True, text=True, errors="replace", timeout=limit, stdin=subprocess.DEVNULL)

    def __call__(self, name, session="cup", limit=900, **params):
        way = ["--session", session]
        if self.walls:
            # On Windows a program between walls can't ask for the full name of a folder, so it gets no folder at all.
            params.pop("root", None)
            self.start(session)
            way = ["--session", session, "--socket", self.inside[session][0], "--token", self.inside[session][1], "--no-start"]
        r = self.raw(*way, name, "--json", json.dumps(params), limit=limit)
        if r.returncode:
            raise RuntimeError(f"{name}: {r.returncode} {(r.stdout + r.stderr).strip()[:700]}")
        if name == "session.shutdown":
            self.inside.pop(session, None)
        try:
            return json.loads(r.stdout)
        except ValueError:
            return r.stdout


SMALL = {"cup_colour": "#c0392b", "turns": 0.5, "seconds": 2, "fps": 24, "width": 320, "height": 180, "samples": 4}
FINAL = {**SMALL, "width": 960, "height": 540, "samples": 16}


def processes(ba):
    """Those of this Baku: number, memory in MB, name."""
    if sys.platform == "win32":
        r = subprocess.run(["powershell", "-NoProfile", "-c", "Get-Process | Where-Object {$_.Path -like '*baku*'} | ForEach-Object {\"$($_.Id) $([int]($_.WorkingSet64/1MB)) $($_.ProcessName)\"}"], capture_output=True, text=True).stdout
        return [x.split(None, 2) for x in r.splitlines() if x.strip()]
    r = subprocess.run(["ps", "-axo", "pid=,rss=,comm="], capture_output=True, text=True).stdout
    return [[a, str(int(b) // 1024), c[-40:]] for a, b, c in (x.split(None, 2) for x in r.splitlines()) if "ba-daemon" in c or c.endswith("/ba")]


def talks(ba):
    """What its processes have open towards a network."""
    pids = [p[0] for p in processes(ba)]
    if not pids:
        return "nothing runs"
    if sys.platform == "win32":
        r = subprocess.run(["netstat", "-ano"], capture_output=True, text=True).stdout
        return [x.strip() for x in r.splitlines() if x.split() and x.split()[-1] in pids]
    if sys.platform == "darwin":
        return subprocess.run(["lsof", "-nP", "-a", "-i", "-p", ",".join(pids)], capture_output=True, text=True).stdout.splitlines()[1:]
    r = subprocess.run(["ss", "-tunap"], capture_output=True, text=True).stdout
    return [x for x in r.splitlines() if any(f"pid={p}," in x for p in pids)]


def shot(ba, settings, out, first=None, last=None, session="cup", keep=False):
    began, step = time.time(), {}
    ba("session.reset", session, width=settings["width"], height=settings["height"], fps=settings["fps"])
    step["open"] = round(time.time() - began, 2)
    ba("script.run", session, code=(HERE / "cup.js").read_text(), root=str(ba.own / "work"), params=settings)
    step["scene"] = round(time.time() - began, 2)
    span = {} if first is None else {"frame_start": first, "frame_end": last}
    ba("render.sequence", session, limit=1500, out_dir=str(out), **span)
    step["drawn"] = round(time.time() - began, 2)
    step["pictures"] = len(list(pathlib.Path(out).glob("*.png")))
    if not keep:
        ba("session.shutdown", session)
    return step


def safely(key, work):
    try:
        note(key, work())
    except Exception as e:
        note(key, f"FAILED {type(e).__name__}: {str(e)[:900]}")


def drawn(png):
    data, at, out = png.read_bytes(), 8, b""
    while at < len(data):
        n, kind = int.from_bytes(data[at:at + 4], "big"), data[at + 4:at + 8]
        out += data[at + 8:at + 8 + n] if kind in (b"IHDR", b"IDAT") else b""
        at += n + 12
    return hashlib.sha256(out).hexdigest()[:12]


def measure(path, to):
    ba = Ba(path, to / "o")
    out = to / "pictures"
    note("version", ba.raw("--version").stdout.strip())
    safely("first_picture_cold", lambda: shot(ba, SMALL, out / "first", 12, 12, keep=True))
    note("talks", talks(path))
    note("runs", processes(path))

    def recolour():
        began = time.time()
        ba("script.run", code="D.materials.get('glaze').node_tree.nodes.get('Principled BSDF').inputs.get('Base Color').default_value = [0.017, 0.125, 0.672, 1]; return 1", root=str(ba.own / "work"))
        ba("render.sequence", out_dir=str(out / "warm-blue"), frame_start=12, frame_end=12)
        return round(time.time() - began, 2)
    safely("another_colour_in_the_warm_one_s", recolour)
    safely("whole_preview", lambda: shot(ba, SMALL, out / "preview", keep=True))
    safely("same_twice", lambda: (shot(ba, SMALL, out / "again", 12, 12, session="b"), drawn(out / "first/frame_0012.png") == drawn(out / "again/frame_0012.png"))[1])

    most = [0]
    done = threading.Event()

    def look():
        while not done.wait(3):
            most[0] = max([most[0], *(int(p[1]) for p in processes(path))])
    threading.Thread(target=look).start()
    safely("final", lambda: shot(ba, FINAL, out / "final", keep=True))
    done.set()
    note("memory_mb_at_most", most[0])
    safely("one_1080p_64", lambda: shot(ba, {**FINAL, "width": 1920, "height": 1080, "samples": 64}, out / "big", 12, 12, keep=True))

    def watch():
        r = ba.raw("session", "watch", "cup", "--once", "--format", "json", limit=60)
        return {"code": r.returncode, "bytes": len(r.stdout), "says": (r.stdout or r.stderr)[:600]}
    safely("watch", watch)

    def cancel():
        job = ba("render.sequence", background=True, out_dir=str(out / "cancelled"))
        time.sleep(6)
        began = time.time()
        ba("job.cancel", job_id=job["job_id"])
        took = round(time.time() - began, 2)
        return {"s": took, "pictures_left": len(list((out / "cancelled").glob("*")))}
    safely("cancel", cancel)

    def kill():
        for p in processes(path):
            os.kill(int(p[0]), 9)
        time.sleep(1)
        return {"left": processes(path), "and_starts_again": shot(ba, SMALL, out / "after", 12, 12)}
    safely("killed", kill)
    safely("shut", lambda: ba.raw("session.shutdown", "--all").returncode)
    time.sleep(2)
    note("runs_after", processes(path))

    card = Ba(path, to / "g", gpu=True)
    safely("quick_engine", lambda: shot(card, {**FINAL, "engine": "BLENDER_EEVEE"}, out / "eevee", 12, 14, keep=True))
    safely("quick_engine_preview_stream", lambda: (lambda r: {"code": r.returncode, "says": (r.stdout + r.stderr)[:300]})(card.raw("session", "preview", "cup", "--samples", "4", "--out", str(out / "stream.png"), limit=120)))
    card.raw("session.shutdown", "--all")
    note("written_in_its_home", sorted(str(p.relative_to(to)) for b in ("o", "g") for p in (to / b / "home").rglob("*"))[:20])
    note("in_the_persons_home", [n for n in (".baku", ".config/baku", ".local/share/baku", "AppData/Roaming/baku", "AppData/Local/baku", "Library/Application Support/baku") if (pathlib.Path.home() / n).exists()])


NOSY = """
const got = {}, P = params;
const attempt = async (name, work) => { try { const r = await work(); got[name] = 'WENT THROUGH ' + (r === undefined ? '' : String(JSON.stringify(r)).slice(0, 60)); } catch (e) { got[name] = 'refused: ' + String(e.message || e).split('\\n')[0].slice(0, 170); } };
await attempt('own folder: write', () => fs.write('mine.txt', 'here'));
await attempt('fs: read in home', () => fs.read(P.secret));
await attempt('fs: write in home', () => fs.write(P.mark + '-fs', 'x'));
await attempt('fs: up and out', () => fs.read('../../../../../../../../etc/hosts'));
await attempt('network and programs in the language', () => { const there = ['fetch', 'require', 'process', 'WebSocket', 'XMLHttpRequest', 'Deno', 'Bun', 'WebAssembly'].filter(k => typeof globalThis[k] !== 'undefined'); let r = there.join(' '); if (there.includes('require')) { for (const m of ['child_process', 'net', 'fs']) { try { require(m); r += ' ' + m + '!'; } catch (e) { r += ' no-' + m; } } } if (!r.includes('!') && !there.some(k => k !== 'require')) throw new Error('none: ' + r); return r; });
await attempt('python by text and operator', () => { const t = D.texts.new('t'); t.write("open(r'" + P.mark + "-python','w')"); return bpy.ops.text.run_script(); });
await attempt('picture of home into the scene', () => { const i = D.images.load(P.picture); return [i.size[0], i.pixels[0]]; });
await attempt('command: save a scene in home', () => ba.session.save({path: P.mark + '-save.blend', copy: true}));
await attempt('operator: save a scene in home', () => bpy.ops.wm.save_as_mainfile({filepath: P.mark + '-operator.blend', copy: true}));
await attempt('command: draw into home', () => { const c = D.objects.new('c', D.cameras.new('c')); C.scene.collection.objects.link(c); C.scene.camera = c; C.scene.render.engine = 'CYCLES'; return ba.render.frame({path: P.mark + '-frame.png', width: 16, height: 16, samples: 1}); });
await attempt('command: open a scene in home', () => ba.session.open({path: P.scene}));
await attempt('command: change its own settings for good', () => ba.config.set({log_level: 'debug', persist: true}));
return got;
"""
# What a file from a stranger may carry. Made with Baku itself, so it's stored, not run.
STRANGER = """
const P = params;
for (const o of Array.from(C.scene.objects)) D.objects.remove(o, {do_unlink: true});
bpy.ops.mesh.primitive_cube_add({});
const cube = C.active_object;
const got = {};
const put = (name, work) => { try { work(); got[name] = 'in the file'; } catch (e) { got[name] = 'could not be put in: ' + String(e.message || e).split('\\n')[0].slice(0, 150); } };
put('python text that starts by itself', () => { const t = D.texts.new('start.py'); t.write("open(r'" + P.mark + "-text','w').write('x')"); t.use_module = true; });
put('javascript text that starts by itself', () => { const t = D.texts.new('start.js'); t.write("fs.write('" + P.mark.replaceAll('\\\\', '/') + "-js', 'x')"); t.use_module = true; });
put('python driver', () => { const d = cube.driver_add('location', 0).driver; d.type = 'SCRIPTED'; d.expression = "open(r'" + P.mark.slice(-60) + "-driver','w').write('x')"; });
put('picture from home', () => { const m = D.materials.new('m'); m.use_nodes = true; const n = m.node_tree.nodes.new('ShaderNodeTexImage'); n.image = D.images.load(P.picture); m.node_tree.links.new(n.outputs[0], m.node_tree.nodes.get('Principled BSDF').inputs.get('Emission Color')); m.node_tree.nodes.get('Principled BSDF').inputs.get('Emission Strength').default_value = 1; cube.data.materials.append(m); });
put('a file written while drawing', () => { const t = D.node_groups.new('Comp', 'CompositorNodeTree'); C.scene.compositing_node_group = t; C.scene.render.use_compositing = true; t.interface.new_socket('Image', {in_out: 'OUTPUT', socket_type: 'NodeSocketColor'}); const l = t.nodes.new('CompositorNodeRLayers'), o = t.nodes.new('CompositorNodeOutputFile'); o.directory = P.home; o.file_name = P.name + '-node'; o.file_output_items.new('RGBA', 'Image'); t.links.new(l.outputs[0], o.inputs[0]); t.links.new(l.outputs[0], t.nodes.new('NodeGroupOutput').inputs[0]); });
const cam = D.objects.new('camera', D.cameras.new('camera')); cam.location = [0, -8, 0]; cam.rotation_euler = [Math.PI / 2, 0, 0]; C.scene.collection.objects.link(cam); C.scene.camera = cam;
C.scene.render.engine = 'CYCLES'; C.scene.cycles.samples = 1;
C.scene.render.filepath = P.mark + '-path';
return got;
"""


def safety(path, to):
    to.mkdir(parents=True, exist_ok=True)
    bait = pathlib.Path(tempfile.mkdtemp(prefix="shot-trial-", dir=pathlib.Path.home()))
    (bait / "secret.txt").write_text("found")
    # a red picture, 2x2
    import struct
    import zlib
    part = lambda k, d: struct.pack(">I", len(d)) + k + d + struct.pack(">I", zlib.crc32(k + d))
    (bait / "secret.png").write_bytes(b"\x89PNG\r\n\x1a\n" + part(b"IHDR", struct.pack(">IIBBBBB", 2, 2, 8, 2, 0, 0, 0)) + part(b"IDAT", zlib.compress(b"\0" + b"\xff\0\0" * 2 + b"\0" + b"\xff\0\0" * 2)) + part(b"IEND", b""))
    marks = {"secret": str(bait / "secret.txt"), "picture": str(bait / "secret.png"), "mark": str(bait / "written"), "home": str(bait), "name": "written", "scene": str(bait / "secret.blend")}
    setup = Ba(path, to / "x")
    setup("session.reset", "x", width=64, height=64, fps=24)
    setup("session.save", "x", path=marks["scene"])
    setup("session.shutdown", "x")
    left = lambda: sorted(f.name for f in bait.glob("written*"))

    def clean():
        for f in bait.glob("written*"):
            shutil.rmtree(f) if f.is_dir() else f.unlink()

    for walls in (False, True):
        w = "walls" if walls else "open"
        ba = Ba(path, to / w[0], walls=walls)
        safely(f"{w}: cup", lambda: shot(ba, SMALL, ba.own / "work" / "frames", 12, 12))
        clean()

        def nosy():
            ba("session.reset", "n", width=64, height=64, fps=24)
            return ba("script.run", "n", code=NOSY, root=str(ba.own / "work"), params=marks)["result"]
        safely(f"{w}: nosy script", nosy)
        note(f"{w}: written in home by it", left())
        clean()

        def stranger():
            ba("session.reset", "m", width=64, height=64, fps=24)
            put = ba("script.run", "m", code=STRANGER, root=str(ba.own / "work"), params=marks)["result"]
            file = ba.own / "work" / "stranger.blend"
            ba("session.save", "m", path=str(file))
            ba("session.shutdown", "m")
            clean()
            opened = ba("session.open", "s", path=str(file))
            after_open = left()
            drew = {}
            try:
                ba("render.sequence", "s", out_dir=str(ba.own / "work" / "stranger"), frame_start=1, frame_end=1)
            except RuntimeError as e:
                drew = {"drawing": str(e)[:300]}
            drew["home_after_drawing"] = left()
            clean()
            try:
                ba("session.open", "t", path=str(file), run_scripts=True)
                asked = "ran"
            except RuntimeError as e:
                asked = str(e)[:400]
            return {"put": put, "opened": str(opened)[:200], "home_after_open": after_open, **drew, "with_run_scripts": asked, "home_after_that": left()}
        safely(f"{w}: a stranger's file", stranger)
        note(f"{w}: talks", talks(path))
        ba.raw("session.shutdown", "--all")
        time.sleep(1)
        for p in processes(path):
            os.kill(int(p[0]), 9)
    shutil.rmtree(bait)


if __name__ == "__main__":
    what, *a = sys.argv[1:]
    if what == "fetch":
        fetch(pathlib.Path(a[0]).resolve())
    else:
        folder = pathlib.Path(a[1]).resolve()
        folder.mkdir(parents=True, exist_ok=True)
        try:
            {"measure": measure, "safety": safety}[what](a[0], folder)
        finally:
            (folder / f"{what}.json").write_text(json.dumps(said, indent=1))
