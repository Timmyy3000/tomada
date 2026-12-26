"""compat.py <folder of the new programs> <folder of the public older ones> <work folder>: which new things make a film the older Tomada refuses, and that it leaves such a film as it was."""
import hashlib, json, os, subprocess, sys

NEW, OLD, WORK = (os.path.abspath(p) for p in sys.argv[1:4])
os.makedirs(WORK + "/media", exist_ok=True)
bad = 0


class Engine:
    def __init__(self, programs, name):
        self.k = 0
        env = dict(os.environ, TOMADA_HOME=f"{WORK}/home-{name}", PATH=programs + os.pathsep + os.environ["PATH"])
        self.p = subprocess.Popen([programs + "/tomada-mcp.exe", "--no-app", "--no-cache", "--root", WORK], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, encoding="utf8", env=env)
        self.contract = self.rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "trial", "version": "1"}})["result"]["serverInfo"]["contract"]
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def send(self, m):
        self.p.stdin.write(json.dumps(m) + "\n")
        self.p.stdin.flush()

    def rpc(self, method, params):
        self.k += 1
        self.send({"jsonrpc": "2.0", "id": self.k, "method": method, "params": params})
        while True:
            line = self.p.stdout.readline()
            if not line:
                raise SystemExit("the engine ended")
            r = json.loads(line)
            if r.get("id") == self.k:
                return r

    def ask(self, tool, film, **a):
        r = self.rpc("tools/call", {"name": tool, "arguments": dict(a, project=film)})["result"]
        said = r["content"][0].get("text", "")
        if r.get("isError"):
            return None, said
        return r.get("structuredContent") or (json.loads(said) if said[:1] in "[{" else {}), ""

    def call(self, tool, film, **a):
        got, why = self.ask(tool, film, **a)
        if got is None:
            raise RuntimeError(f"{tool}: {why[:500]}")
        return got

    def edit(self, film, *ops):
        return self.call("edit_apply", film, expected_revision=self.call("project_status", film)["head_revision"], ops=list(ops))

    def close(self):
        self.p.stdin.close()
        self.p.wait(30)


def sums(film):
    return {x: hashlib.sha256(open(WORK + "/" + film + x, "rb").read()).hexdigest() for x in ("", "-wal") if os.path.exists(WORK + "/" + film + x) and os.path.getsize(WORK + "/" + film + x)}


def ff(*a):
    subprocess.run([NEW + "/ffmpeg.exe", "-v", "error", "-y", *a], check=True)


ff("-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=8", "-f", "lavfi", "-i", "sine=f=330:d=8", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", WORK + "/media/one.mp4")
ff("-f", "lavfi", "-i", "mandelbrot=s=640x360:r=30", "-t", "8", "-c:v", "libx264", "-pix_fmt", "yuv420p", WORK + "/media/two.mp4")
LABEL = {"op": "add_text", "id": "label", "text": "Label", "font": "DM Sans 700", "size_px": 40, "x": 200, "y": 120, "start": 0, "duration": 5}


def replaced(e, f):
    take = e.call("media_import", f, path="media/two.mp4")["hash"]
    e.edit(f, {"op": "replace_media", "clip": "one", "media": take})


# name: what is done to a film that has the clip `one`. What is expected of the older Tomada: False, it refuses.
CASES = {
    "nothing new": (True, lambda e, f: e.edit(f, LABEL)),
    "speed ramp": (False, lambda e, f: e.edit(f, {"op": "set_speed", "clip": "one", "speed": "1/2", "at": 3, "duration": 1})),
    "moment": (False, lambda e, f: (e.edit(f, {"op": "set_moment", "id": "boom", "at": 2}), e.edit(f, dict(LABEL, start={"moment": "boom"}, duration=1)))),
    "blend": (False, lambda e, f: (e.edit(f, LABEL), e.edit(f, {"op": "set_layer", "layer": "label", "blend": "add"}))),
    "follow": (False, lambda e, f: (e.edit(f, LABEL), e.edit(f, {"op": "set_layer", "layer": "label", "follow": {"clip": "one", "x": 200, "y": 150, "at": 1}}))),
    "a layer that is only an effect": (False, lambda e, f: e.edit(f, {"op": "add_vector", "id": "burst", "effect": "sparks", "start": 1, "duration": 2})),
    "green_screen on a clip": (True, lambda e, f: e.edit(f, {"op": "add_effect", "clip": "one", "effect": "green_screen", "id": "key"})),
    "grade on a clip": (True, lambda e, f: e.edit(f, {"op": "add_effect", "clip": "one", "effect": "grade", "id": "look", "params": {"shadows": "#5f7f90"}})),
    "replace_media": (True, replaced),
}
new, old = Engine(NEW, "new"), Engine(OLD, "old")
print("NEW contract", new.contract, "- OLD contract", old.contract)
for n, (opens, make) in enumerate(CASES.values()):
    for undone in (False, True) if not opens else (False,):
        f = f"case{n}{'u' if undone else ''}.toma"
        what = list(CASES)[n] + (", undone again" if undone else "")
        try:
            maker = Engine(NEW, "make")
            maker.call("project_create", f, width=640, height=360, frame_rate="30")
            m = maker.call("media_import", f, path="media/one.mp4")["hash"]
            maker.edit(f, {"op": "add_clip", "id": "one", "media": m, "stream": "video", "start": 0, "duration": 8, "sound": True})
            before = maker.call("project_status", f)["head_revision"]
            make(maker, f)
            if undone:
                maker.call("edit_undo", f, expected_revision=maker.call("project_status", f)["head_revision"], to=before)
            maker.close()
        except (RuntimeError, SystemExit) as e:
            bad += 1
            print("WRONG", what, "- not made:", e)
            continue
        was = sums(f)
        reader = Engine(OLD, "read")
        got, why = reader.ask("project_status", f)
        drawn = reader.ask("render_png", f, frame=60)[1] if got else ""
        written, wont = reader.ask("edit_apply", f, expected_revision=(got or {}).get("head_revision", 1), ops=[dict(LABEL, id="old", y=300)]) if not got else (None, "")
        reader.close()
        same = sums(f) == was
        clean = "newer" in why and "newer" in wont if not got else not drawn
        ok = bool(got) == opens and clean and same and not written
        bad += not ok
        print("good " if ok else "WRONG", what, "- the older one", "opens it" if got else "refuses it", "- the file", "is as it was" if same else "HAS CHANGED", "-", (why or drawn)[:260].replace("\n", " "))
new.close(), old.close()
print(bad, "failed")
sys.exit(bool(bad))
