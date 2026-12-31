"""An agent outside the app, for the trial of the new engine. Standard library only, for Windows and macOS.
agent.py save <programs> <out.json> <folder>...   what this engine reads in every project there, and frames it draws
agent.py diff <a.json> <b.json>
agent.py work <programs> <folder> <speech file> <picture of a person>   import, export, zoom, speech, a cutout, started in the film's folder"""
import hashlib, json, os, pathlib, re, subprocess, sys, tempfile, time

EXE = ".exe" if os.name == "nt" else ""
bad = 0


def check(what, ok, more=""):
    global bad
    bad += not ok
    print("good " if ok else "WRONG", what, more, flush=True)


class Engine:
    def __init__(self, programs, folder):
        env = dict(os.environ, TOMADA_FFMPEG=str(programs / ("ffmpeg" + EXE)), TOMADA_FFPROBE=str(programs / ("ffprobe" + EXE)))
        # A relative root, from the film's folder, as agents start it.
        self.p = subprocess.Popen([str(programs / ("tomada-mcp" + EXE)), "--no-app", "--root", "."], cwd=folder, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        self.k = 0
        self.info = self.rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "trial", "version": "1"}})["result"]["serverInfo"]
        self.contract = self.info["contract"]
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def send(self, m):
        self.p.stdin.write(json.dumps(m).encode() + b"\n")
        self.p.stdin.flush()

    def rpc(self, method, params):
        self.k += 1
        self.send({"jsonrpc": "2.0", "id": self.k, "method": method, "params": params})
        while True:
            r = json.loads(self.p.stdout.readline())
            if r.get("id") == self.k:
                return r

    def ask(self, tool, **a):
        r = self.rpc("tools/call", {"name": tool, "arguments": a})["result"]
        said = r.get("structuredContent") or json.loads(r["content"][0]["text"])
        return bool(r.get("isError")), said

    def call(self, tool, **a):
        wrong, said = self.ask(tool, **a)
        if wrong:
            raise RuntimeError(f"{tool}: {json.dumps(said)[:700]}")
        return said

    def close(self):
        self.p.stdin.close()
        self.p.wait(30)


def save(programs, out, *folders):
    seen = {}
    for folder in map(pathlib.Path, folders):
        for film in sorted(folder.glob("*.toma")):
            e = Engine(programs, folder)
            s = e.call("project_status", project=film.name, detail="full")
            pictures = {}
            for f in (15, 75):
                name = f"seen-{f}.png"
                e.call("render_png", project=film.name, frame=f, output=name, overwrite=True)
                pictures[f] = hashlib.sha256((folder / name).read_bytes()).hexdigest()
                (folder / name).unlink()
            seen[f"{folder.name}/{film.name}"] = {"contract": e.contract, "revision": s["head_revision"], "state": s["state"], "media": s.get("media"), "pictures": pictures}
            e.close()
    pathlib.Path(out).write_text(json.dumps(seen))
    print(out, {k: (v["contract"], v["revision"]) for k, v in seen.items()})


def paths(a, b, at=""):
    if type(a) is not type(b):
        return [f"{at}: {json.dumps(a)[:80]} -> {json.dumps(b)[:80]}"]
    if isinstance(a, dict):
        return [x for k in sorted({*a, *b}) for x in (paths(a[k], b[k], f"{at}.{k}") if k in a and k in b else [f"{at}.{k}: only in the {'first' if k in a else 'second'}"])]
    if isinstance(a, list) and len(a) == len(b):
        return [x for i, (p, q) in enumerate(zip(a, b)) for x in paths(p, q, f"{at}[{i}]")]
    return [] if a == b else [f"{at}: {json.dumps(a)[:80]} -> {json.dumps(b)[:80]}"]


def diff(one, two):
    a, b = (json.loads(pathlib.Path(x).read_text()) for x in (one, two))
    check("there are projects, the same ones", len(a) > 0 and a.keys() == b.keys(), str(len(a)))
    for k in a:
        for part in ("revision", "state", "media", "pictures"):
            d = paths(a[k][part], b[k][part])
            check(f"{k}: {part} the same, contract {a[k]['contract']} and {b[k]['contract']}", not d, "; ".join(d[:6]))


def work(programs, folder, speech, person):
    folder = pathlib.Path(folder)
    (folder / "media").mkdir(parents=True, exist_ok=True)
    before = sorted(x.name for x in programs.iterdir())
    ff = lambda *a: subprocess.run([str(programs / ("ffmpeg" + EXE)), "-v", "error", "-y", *map(str, a)], check=True)
    ff("-loop", 1, "-i", person, "-vf", "scale=640:640,zoompan=z='1+on/600':d=1:s=640x640:fps=30,format=yuv420p", "-t", 1, "-c:v", "libx264", folder / "media/person.mp4")
    ff("-f", "lavfi", "-i", "color=c=0x203040:s=640x360:r=30", "-i", speech, "-shortest", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", folder / "media/talk.mp4")
    ff("-f", "lavfi", "-i", "testsrc2=s=1280x720:r=30:d=4", "-vf", "noise=alls=20:allf=t", "-c:v", "libx264", "-pix_fmt", "yuv420p", folder / "media/busy.mp4")
    e, P = Engine(programs, folder), "Beside.toma"
    print("contract", e.contract)
    try:
        e.call("project_create", project=P, width=1280, height=720, frame_rate="30")
        media = {n: e.call("media_import", project=P, path=f"media/{n}.mp4")["hash"] for n in ("person", "talk", "busy")}
        check("three files imported by their place under the film's folder", len(media) == 3)
        e.call("edit_apply", project=P, expected_revision=0, ops=[{"op": "add_clip", "id": "busy", "media": media["busy"], "stream": "video", "track": 0, "start": 0, "source_in": 0, "duration": 4},
            {"op": "add_clip", "id": "who", "media": media["person"], "stream": "video", "track": 1, "start": 0, "source_in": 0, "duration": 1}])
        sizes = {}
        for q in (None, "draft", "standard", "high"):
            e.call("render_range", project=P, output=f"beside-{q}.mp4", overwrite=True, **({"quality": q} if q else {}))
            sizes[q] = (folder / f"beside-{q}.mp4").stat().st_size
        same = (folder / "beside-None.mp4").read_bytes() == (folder / "beside-standard.mp4").read_bytes()
        check("exports in the film's folder: draft, standard and high, and standard is what it is without a choice", sizes["draft"] < sizes["standard"] < sizes["high"] and same, str(sizes))
        rev = lambda: e.call("project_status", project=P)["head_revision"]
        z = e.call("edit_apply", project=P, expected_revision=rev(), ops=[{"op": "set_transform", "clip": "busy", "zoom": {"x": 900, "y": 200, "by": 2, "start": 1, "end": 2}}])
        check("zoom to a point", True, json.dumps(z)[:200])
    except Exception as x:
        check("the first steps", False, str(x))

    def big(what, tool, **a):
        t = time.time()
        wrong, said = e.ask(tool, project=P, **a)
        if wrong:
            words = said if isinstance(said, str) else json.dumps(said, ensure_ascii=False)
            print("asks:", words[:500])
            m = re.search(r'again with download: \\?"([^"\\]+)', words)
            if m:
                wrong, said = e.ask(tool, project=P, download=m[1], **a)
        check(what, not wrong, f"{time.time() - t:.0f} s; {json.dumps(said, ensure_ascii=False)[:500]}")
        return None if wrong else said

    big("speech is written down", "transcribe", media=media["talk"])
    m = big("a person is cut out", "matte_make", clip="who")
    if m:
        try:
            e.call("edit_apply", project=P, expected_revision=rev(), ops=[{"op": "set_mask", "clip": "who", "mask": m["mask"]}])
            e.call("render_png", project=P, frame=10, output="beside-cutout.png", overwrite=True)
            check("and stands in the film", True, str(m.get("device")))
        except Exception as x:
            check("and stands in the film", False, str(x))
    e.close()
    print("new beside the programs:", sorted({x.name for x in programs.iterdir()} - set(before)))
    print("in the film's folder:", sorted(x.name for x in folder.iterdir()))


def who(programs):
    e = Engine(programs, tempfile.mkdtemp())
    print("ENGINE says of itself:", json.dumps(e.info), hashlib.sha256((programs / ("tomada-mcp" + EXE)).read_bytes()).hexdigest())
    e.close()


mode, *rest = sys.argv[1:]
if mode == "diff":
    diff(*rest)
else:
    {"save": save, "work": work, "who": who}[mode](pathlib.Path(rest[0]).resolve(), *rest[1:])
sys.exit(1 if bad else 0)
