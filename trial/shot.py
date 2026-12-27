"""shot.py <Tomada.app> <folder for the results>: the guide's cup, made by the engine inside the app, started as an agent starts it.
The app keeps the mark of a download. First as it is before anybody allowed it, then as it is after."""
import json, os, pathlib, re, shutil, subprocess, sys, tempfile, time, uuid

APP, OUT = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
PROGRAMS = APP / "Contents/MacOS"
OUT.mkdir(parents=True, exist_ok=True)
bad = 0


def check(what, ok, more=""):
    global bad
    bad += not ok
    print("ok  " if ok else "FAIL", what, more, flush=True)


def mark(flags):
    subprocess.run(["xattr", "-r", "-w", "com.apple.quarantine", f"{flags};{int(time.time()):x};Safari;{uuid.uuid4()}", APP], check=True)
    print("mark:", subprocess.run(["xattr", "-p", "com.apple.quarantine", PROGRAMS / "tomada-mcp"], capture_output=True, text=True).stdout.strip())


class Engine:
    def __init__(self, folder):
        # What an agent gives: its own small environment, and no variables of ours.
        env = {k: os.environ[k] for k in ("HOME", "USER", "LOGNAME", "TMPDIR", "CI") if k in os.environ} | {"PATH": "/usr/bin:/bin:/usr/sbin:/sbin"}
        # As the app and `npx tomada setup` name them to it.
        env |= {"TOMADA_FFMPEG": str(PROGRAMS / "ffmpeg"), "TOMADA_FFPROBE": str(PROGRAMS / "ffprobe")}
        self.p = subprocess.Popen([PROGRAMS / "tomada-mcp", "--no-app", "--root", "."], cwd=folder, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=open(OUT / "engine-errors.txt", "ab"))
        self.k = 0

    def rpc(self, method, params):
        self.k += 1
        self.p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": self.k, "method": method, "params": params}).encode() + b"\n")
        self.p.stdin.flush()
        for line in self.p.stdout:
            r = json.loads(line)
            if r.get("id") == self.k:
                return r["result"]
        raise RuntimeError(f"the engine ended with {self.p.wait()}")

    def begin(self):
        info = self.rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "trial", "version": "1"}})["serverInfo"]
        self.p.stdin.write(b'{"jsonrpc":"2.0","method":"notifications/initialized"}\n')
        return info

    def ask(self, tool, **a):
        r = self.rpc("tools/call", {"name": tool, "arguments": a})
        return bool(r.get("isError")), r.get("structuredContent") or r["content"][0].get("text", "")


def screen(name):
    subprocess.run(["screencapture", "-x", OUT / f"{name}.png"])


folder = pathlib.Path.home() / "Documents/Tomada/shot"
folder.mkdir(parents=True)
P = "film.toma"
CUP = """
bpy.ops.mesh.primitive_cylinder_add({radius:1,depth:2,vertices:96});
const cup=C.active_object, m=D.materials.new('glaze'); m.use_nodes=true;
const p=m.node_tree.nodes.get('Principled BSDF').inputs;
p.get('Base Color').default_value=[...params.colour,1]; p.get('Roughness').default_value=0.25;
cup.data.materials.append(m);
cup.rotation_euler=[0.4,0,0]; cup.keyframe_insert('rotation_euler',{frame:0});
cup.rotation_euler=[0.4,0,3.1]; cup.keyframe_insert('rotation_euler',{frame:params.frames});
const l=D.objects.new('light',D.lights.new('light','AREA')); l.data.energy=600; l.data.size=3; l.location=[3,-4,5]; l.rotation_euler=[0.8,0,0.6];
C.scene.collection.objects.link(l);
const c=D.objects.new('camera',D.cameras.new('camera')); c.location=[0,-8,0]; c.rotation_euler=[1.5708,0,0];
C.scene.collection.objects.link(c); C.scene.camera=c;"""

print("== the app as a browser and Finder leave it, not allowed yet")
mark("0083")
e = Engine(folder)
try:
    import signal

    def late(*_):
        raise TimeoutError("no answer in 45 s")
    signal.signal(signal.SIGALRM, late)
    signal.alarm(45)
    print("NOTE the engine answers before anybody allowed the app:", e.begin())
except Exception as x:
    print("NOTE before anybody allowed the app the engine doesn't answer an agent:", x, "- it", "runs" if e.p.poll() is None else f"ended with {e.p.poll()}")
signal.alarm(0)
time.sleep(2)
screen("not-allowed")
e.p.kill()
subprocess.run(["pkill", "CoreServicesUIAgent"])

print("== as it is after Open Anyway: the mark stays, with the yes in it")
mark("00c3")
e = Engine(folder)
signal.alarm(60)
try:
    print("engine:", e.begin())
    check("the engine in the marked app answers an agent", True)
except Exception as x:
    screen("allowed-no-answer")
    check("the engine in the marked app answers an agent", False, str(x))
    sys.exit(1)
signal.alarm(0)

e.ask("project_create", project=P, width=1920, height=1080, frame_rate="30")
order = dict(project=P, name="cup", seconds=2, quality="preview", minutes=15, settings={"colour": [0.8, 0.05, 0.03]}, script=CUP)
wrong, said = e.ask("shot_make", **order)
words = said if isinstance(said, str) else json.dumps(said, ensure_ascii=False)
print("asks:", words[:1200])
phrase = re.search(r'again with download: \\?"([^"\\]+)', words)
check("the first time it is refused, with a phrase to agree with", wrong and bool(phrase))
if not phrase:
    sys.exit(1)
t = time.time()
wrong, said = e.ask("shot_make", download=phrase[1], **order)
took = time.time() - t
print("said:", json.dumps(said, ensure_ascii=False)[:1500])
check("the cup is made", not wrong, f"{took:.0f} s with the download")
screen("after-the-shot")
if wrong:
    log = subprocess.run(["log", "show", "--last", "10m", "--style", "syslog", "--predicate", 'eventMessage CONTAINS "deny" AND eventMessage CONTAINS "ba("'], capture_output=True, text=True).stdout
    print("denied:", *log.splitlines()[-40:], sep="\n")
    sys.exit(1)

for f in sorted((folder / "shots").iterdir()):
    print("made:", f.name, f.stat().st_size)
    shutil.copy(f, OUT)
film = next(f for f in (folder / "shots").iterdir() if f.suffix in (".mov", ".webm", ".mp4", ".mkv"))
probe = lambda *a: subprocess.run([PROGRAMS / "ffprobe", "-v", "error", *a, "-of", "json", film], capture_output=True, text=True, check=True).stdout
s = json.loads(probe("-count_frames", "-select_streams", "v", "-show_entries", "stream=codec_name,pix_fmt,width,height,nb_read_frames,r_frame_rate"))["streams"][0]
print("film:", s)
check("it is 60 frames, a quarter of the canvas", (s["nb_read_frames"], s["width"], s["height"]) == ("60", 480, 270))


def frame(at, form):
    return subprocess.run([PROGRAMS / "ffmpeg", "-v", "error", "-i", film, "-vf", f"select=eq(n\\,{at})", "-frames:v", "1", "-pix_fmt", "rgba", "-f", "rawvideo", "-"], capture_output=True, check=True).stdout


w, h = s["width"], s["height"]
looks = {}
for at in (0, 30, 59):
    px = frame(at, "rgba")
    at_ = lambda x, y: tuple(px[(y * w + x) * 4:(y * w + x) * 4 + 4])
    full = sum(px[i] > 200 for i in range(3, len(px), 4)) / (w * h)
    looks[at] = {"corner": at_(3, 3), "middle": at_(w // 2, h // 2), "filled": round(full, 3)}
print("looks:", looks)
check("clear around, a red cup in the middle", all(v["corner"][3] == 0 and v["middle"][3] > 200 and v["middle"][0] > 2 * v["middle"][2] and 0.05 < v["filled"] < 0.6 for v in looks.values()))
check("and it turns or its light does: the frames differ", frame(0, "") != frame(30, ""))

wrong, said = e.ask("edit_apply", project=P, expected_revision=e.ask("project_status", project=P)[1]["head_revision"], ops=[
    {"op": "add_clip", "id": "cup", "media": said["media"]["hash"] if isinstance(said.get("media"), dict) else said["media"], "stream": "video", "start": 0, "duration": 2}])
check("it goes on the timeline", not wrong, json.dumps(said)[:200])
wrong, said = e.ask("render_png", project=P, frame=30, output="cup-in-the-film.png")
check("and is drawn in the film", not wrong, "" if not wrong else str(said)[:300])
if not wrong:
    shutil.copy(folder / "cup-in-the-film.png", OUT)
t = time.time()
wrong, said = e.ask("shot_make", project=P, name="cup", quality="preview", minutes=15, seconds=2, settings={"colour": [0.02, 0.12, 0.67]})
check("another colour without the script, and no question any more", not wrong, f"{time.time() - t:.0f} s" + (str(said)[:400] if wrong else ""))
for f in (folder / "shots").iterdir():
    shutil.copy(f, OUT)
# Where it was put, and whether it has the mark of a download too.
home = next(pathlib.Path.home().glob("Library/Application Support/Tomada/**/baku-0.7.5"), None) or next(pathlib.Path.home().glob("Library/Caches/**/baku-0.7.5"), None)
print("Blender is in", home, "mark:", subprocess.run(["xattr", "-lr", home], capture_output=True, text=True).stdout.count("com.apple.quarantine") if home else "-")
e.p.stdin.close()
e.p.wait(30)
check("nothing of Blender is left running", subprocess.run(["pgrep", "-fl", "baku-0.7.5"], capture_output=True, text=True).stdout == "")
print(bad, "failed")
sys.exit(bool(bad))
