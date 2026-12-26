"""watch.py <app's folder> <out>: a film shown in the floating preview alone, seen from outside, with no debugger: that would wake a hidden page."""
import glob, hashlib, json, os, re, subprocess, sys, time

WIN = os.name == "nt"
APP, OUT = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2])
HERE = os.path.dirname(os.path.abspath(__file__))
X = ".exe" if WIN else ""
FF, EXE = f"{APP}/ffmpeg{X}", f"{APP}/tomada-desktop{X}"
FILMS = os.path.expanduser("~/Documents/Tomada")
HOME = os.path.join(os.environ["APPDATA"], "Tomada") if WIN else os.path.expanduser("~/Library/Application Support/Tomada")
bad, T0 = 0, time.time()
os.makedirs(OUT, exist_ok=True)
os.makedirs(FILMS + "/media", exist_ok=True)


def say(*a):
    print(f"{time.time() - T0:5.0f} s ", *a, flush=True)


def check(what, ok, more=""):
    global bad
    bad += not ok
    say("good " if ok else "WRONG", what, more)
    return ok


def run(*a, t=60):
    try:
        r = subprocess.run(a, capture_output=True, text=True, encoding="utf8", errors="replace", timeout=t)
    except subprocess.TimeoutExpired:
        say("   no answer:", " ".join(map(str, a))[:160])
        return ""
    return (r.stdout + r.stderr).strip()


def ps(file, *a):
    return run("powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", f"{HERE}/{file}", *map(str, a), t=90)


class Engine:
    def __init__(self):
        self.k = 0
        self.p = subprocess.Popen([f"{APP}/tomada-mcp{X}", "--no-app", "--root", FILMS], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, encoding="utf8", env=dict(os.environ, TOMADA_HOME=OUT + "/other", PATH=APP + os.pathsep + os.environ["PATH"]))
        self.rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "trial", "version": "1"}})
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def send(self, m):
        self.p.stdin.write(json.dumps(m) + "\n")
        self.p.stdin.flush()

    def rpc(self, method, params):
        self.k += 1
        self.send({"jsonrpc": "2.0", "id": self.k, "method": method, "params": params})
        while True:
            r = json.loads(self.p.stdout.readline())
            if r.get("id") == self.k:
                return r

    def call(self, tool, file, **a):
        r = self.rpc("tools/call", {"name": tool, "arguments": dict(a, project=file)})["result"]
        if r.get("isError"):
            raise SystemExit(f"{tool}: {r['content'][0]['text'][:900]}")
        return r.get("structuredContent") or json.loads(r["content"][0]["text"])

    def edit(self, file, *ops):
        return self.call("edit_apply", file, expected_revision=self.call("project_status", file)["head_revision"], ops=list(ops))


def windows():
    """Of Tomada: title, x, y, width, height."""
    if WIN:
        return [(w["title"], w["x"], w["y"], w["w"], w["high"], w["h"]) for w in json.loads(ps("win.ps1", "windows").splitlines()[-1])["windows"] if w["visible"] and w["w"] > 100]
    s = 'tell application "System Events" to tell process "tomada-desktop"\nset o to ""\nrepeat with w in windows\nset {x, y} to position of w\nset {a, b} to size of w\nset o to o & (name of w) & "|" & x & "|" & y & "|" & a & "|" & b & linefeed\nend repeat\nreturn o\nend tell'
    out = [l.split("|") for l in run("/usr/bin/osascript", "-e", s).splitlines() if l.count("|") == 4]
    return [(l[0], *map(int, l[1:]), 0) for l in out]


small = lambda: next((w for w in windows() if w[3] < 700), None)
editor = lambda: next((w for w in windows() if w[3] >= 700), None)


def picture(name):
    f = f"{OUT}/{name}.png"
    if WIN:
        ps("win.ps1", "picture", f)
    else:
        run("screencapture", "-x", f)
    return f


def crop(w):
    """The picture's middle, away from what is written over it at its edges."""
    return f"{w[3] // 2 // 2 * 2}:{w[4] // 3 // 2 * 2}:{w[1] + w[3] // 4}:{w[2] + w[4] // 3}"


def seen(w, sec=2.0):
    """How many different pictures the small window shows in `sec`."""
    out = set()
    if WIN:
        cw, ch, x, y = crop(w).split(":")
        r = run(FF, "-v", "error", "-f", "gdigrab", "-framerate", "15", "-offset_x", x, "-offset_y", y, "-video_size", f"{cw}x{ch}", "-t", str(sec), "-i", "desktop", "-f", "framemd5", "-")
        out = {l.split(",")[-1].strip() for l in r.splitlines() if l and l[0] != "#"}
        if not out:
            say("   grab:", r[:200])
    else:
        n = 0
        end = time.time() + sec
        while time.time() < end:
            n += 1
            run("screencapture", "-x", f"{OUT}/s{n}.png")
        for k in range(1, n + 1):
            out.add(run(FF, "-v", "error", "-i", f"{OUT}/s{k}.png", "-vf", f"crop={crop(w)}", "-f", "md5", "-"))
            os.remove(f"{OUT}/s{k}.png")
    return out


def light(name, w):
    r = run(FF, "-v", "info", "-i", f"{OUT}/{name}.png", "-vf", f"crop={crop(w)},signalstats,metadata=print", "-f", "null", "-")
    return {k: float(v) for k, v in re.findall(r"signalstats\.(YAVG|YMIN|YMAX|SATAVG)=([\d.]+)", r)}


def press(w, name):
    r = ps("press.ps1", w[5], name) if WIN else run(f"{OUT}/ax", "tomada-desktop", "press" if name != "list" else "dump", *([] if name == "list" else [name]))
    say("  ", (r if name != "list" else r.replace("\n", " | "))[:900])
    return r


front = lambda: run("/usr/bin/osascript", "-e", 'tell application "System Events" to get name of first process whose frontmost is true')


class Typist:
    def __init__(self):
        self.sent = 0
        if WIN:
            self.p = subprocess.Popen(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-STA", "-File", f"{HERE}/typist.ps1", OUT])
            time.sleep(6)
        else:
            open(f"{OUT}/chat.txt", "w").write("")
            run("/usr/bin/open", "-a", "TextEdit", f"{OUT}/chat.txt")
            time.sleep(4)

    def start(self, *args):
        if WIN:
            line = " ".join(f'"{a}"' for a in args)
            open(f"{OUT}/go.tmp", "w", encoding="utf8").write(f"{EXE}\n{line}\n")
            os.rename(f"{OUT}/go.tmp", f"{OUT}/go.txt")
        else:
            say("  ", run("/usr/bin/open", "-g", "-n", "-a", "/Applications/Tomada.app", "--args", *args) or "open: ok")

    def on(self, sec):
        """Types for so long. Who else had the keyboard meanwhile, and what of the typing is missing."""
        if WIN:
            for f in ("lost.txt",):
                if os.path.exists(f"{OUT}/{f}"):
                    os.remove(f"{OUT}/{f}")
            time.sleep(sec)
            sent, came, is_front = open(f"{OUT}/typed.txt").read().split()
            lost = open(f"{OUT}/lost.txt", encoding="utf8", errors="replace").read().split("\n") if os.path.exists(f"{OUT}/lost.txt") else []
            return [l for l in lost if l], int(sent) - int(came), is_front == "True"
        lost, end = [], time.time() + sec
        while time.time() < end:
            who = front()
            if who != "TextEdit" and (not lost or lost[-1] != who):
                lost.append(who)
            run("/usr/bin/osascript", "-e", 'tell application "System Events" to keystroke "x"')
            self.sent += 1
        came = run("/usr/bin/osascript", "-e", 'tell application "System Events" to tell process "TextEdit" to get value of text area 1 of scroll area 1 of window 1')
        return lost, self.sent - came.count("x"), front() == "TextEdit"

    def front(self):
        if WIN:
            open(f"{OUT}/front", "w").close()
        else:
            run("/usr/bin/open", "-a", "TextEdit")
        time.sleep(1.5)


def record():
    for f in glob.glob(HOME + "/sessions/*.json"):
        try:
            return json.load(open(f, encoding="utf8"))
        except (OSError, ValueError):
            pass
    return {}


def answer(ask, sec=45):
    end = time.time() + sec
    while time.time() < end:
        said = record().get("watch") or []
        a = next((a for a in (said if isinstance(said, list) else [said]) if a["ask"] == ask), {})
        if a.get("ask") == ask:
            return a
        time.sleep(0.25)
    return {}


running = lambda: ("tomada-desktop" in run("tasklist", "/fi", "imagename eq tomada-desktop.exe")) if WIN else bool(run("pgrep", "-f", "Tomada.app/Contents/MacOS/tomada-desktop"))
log = lambda: open(os.path.join(os.environ["LOCALAPPDATA"], "dev.tomada.desktop/logs/tomada.log") if WIN else os.path.expanduser("~/Library/Logs/dev.tomada.desktop/tomada.log"), encoding="utf8", errors="replace").read()

if not WIN:
    say(run("swiftc", "-o", f"{OUT}/ax", f"{HERE}/../desktop/scripts/mac-ax.swift", t=200) or "ax built")
run(FF, "-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=s=1280x720:r=30:d=40", "-f", "lavfi", "-i", "sine=f=220:d=40", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", FILMS + "/media/moves.mp4", t=200)
e = Engine()
for name in ("Moves", "Other"):
    f = name + ".toma"
    e.call("project_create", f, width=1280, height=720, frame_rate="30")
    m = e.call("media_import", f, path="media/moves.mp4")["hash"]
    e.edit(f, {"op": "add_clip", "id": "moves", "media": m, "stream": "video", "track": 0, "start": 0, "source_in": 0, "duration": 40, "sound": True})
FILM, OTHER = f"{FILMS}/Moves.toma", f"{FILMS}/Other.toma"
say("films made")

typist = Typist()
lost, gone, is_front = typist.on(3)
check("the typist has the keyboard before anything starts", not lost and gone <= 1 and is_front, f"{lost} {gone} {is_front}")

say("== started to watch")
t = time.time()
typist.start(FILM, "--watch", "first-1", "--at", "5")
seen_editor, w = False, None
while time.time() - t < 45 and not w:
    all_ = windows()
    seen_editor |= any(x[3] >= 700 for x in all_)
    w = next((x for x in all_ if x[3] < 700), None)
say(f"small window after {time.time() - t:.1f} s:", w)
if not check("the small window comes", bool(w), str(windows())):
    picture("nothing"); say(record()); say(log()); sys.exit(1)
a = answer("first-1")
check("the app's record says it is shown", a.get("shown") is True, json.dumps(a, ensure_ascii=False))
lost, gone, is_front = typist.on(6)
check("the typist kept the keyboard", not lost and gone <= 1 and is_front, f"{lost} {gone} {is_front}")
check("no editor's window was ever seen", not seen_editor and not editor(), str(windows()))
w = small()
picture("paused")
l = light("paused", w)
check("the paused film is there, in colour", l.get("SATAVG", 0) > 25 and l.get("YMAX", 0) > 150, str(l))
check("and it stands still", len(seen(w)) == 1)
has = press(w, "list")
press(w, "Play")
time.sleep(2)
for k in range(3):
    n = len(seen(w))
    check(f"it plays ({k + 1})", n >= (4 if WIN else 3), f"{n} different pictures in 2 s")
    time.sleep(3)
picture("playing")
press(w, "Pause")
time.sleep(1.5)
typist.front()

say("== an agent's edit while nobody has the editor open")
before = seen(w, 1)
font = e.call("asset_import", "Moves.toma", path="DM Sans 700", kind="font")["hash"]
e.edit("Moves.toma", {"op": "add_text", "id": "big", "text": "CHANGED", "font": font, "size_px": 220, "x": 640, "y": 440, "align": "center", "color": "#ffffff", "start": 0, "duration": 40})
came = 0
for _ in range(20):
    now = seen(w, 0.6)
    if now != before:
        came = 1
        break
time.sleep(1)
picture("edited")
check("the picture follows it where it stands", bool(came))

say("== asked again, for another place")
before = seen(w, 1)
typist.start(FILM, "--watch", "again-2", "--at", "20")
a = answer("again-2")
lost, gone2, is_front = typist.on(4)
check("the same film goes there", a.get("shown") is True and seen(w, 1) != before, json.dumps(a, ensure_ascii=False))
check("with the keyboard left alone and no editor", not lost and is_front and not editor(), f"{lost} {is_front} {windows()}")
picture("at-20")

say("== asked for another film")
typist.start(OTHER, "--watch", "other-3")
a = answer("other-3")
check("the film that is open stays, and it says so", a.get("shown") is False and "Moves" in a.get("says", ""), json.dumps(a, ensure_ascii=False))
check("in the same window", bool(small()) and not editor() and record().get("projects", [{}])[0].get("path", "").endswith("Moves.toma"))

say("== Open editor, then asked to watch beside it")
press(small(), "Open editor")
time.sleep(4)
check("the editor is there at the same film", bool(editor()) and not small(), str(windows()))
picture("editor")
typist.front()
typist.start(FILM, "--watch", "beside-4", "--at", "8")
a = answer("beside-4")
lost, gone3, is_front = typist.on(5)
check("the small window comes, the editor stays behind", a.get("shown") is True and bool(small()) and bool(editor()) and not lost and is_front, f"{a} {lost} {is_front} {windows()}")
picture("beside")
if WIN:
    ps("press.ps1", small()[5], "Close the preview")
    subprocess.run(["powershell", "-NoProfile", "-c", "Get-Process tomada-desktop | % { [void]$_.CloseMainWindow() }"])
else:
    # With the small window open too: Cmd+Q ends all of it.
    run("/usr/bin/open", "-a", "/Applications/Tomada.app"); time.sleep(1)
    run("/usr/bin/osascript", "-e", 'tell application "System Events" to keystroke "q" using command down')
for _ in range(30):
    if not running():
        break
    time.sleep(0.5)
check("closed, it ends", not running())

say("== a film that can't be opened")
open(f"{FILMS}/Broken.toma", "w").write("not a film")
typist.front()
typist.start(f"{FILMS}/Broken.toma", "--watch", "broken-5")
a = answer("broken-5")
time.sleep(2)
w = small()
check("it says why, small", a.get("shown") is False and bool(w) and not editor(), json.dumps(a, ensure_ascii=False))
picture("broken")
if w:
    press(w, "list")
    press(w, "Close the preview")
for _ in range(30):
    if not running():
        break
    time.sleep(0.5)
check("the small window closed, Tomada ends", not running())
def ends(sec=20):
    for _ in range(sec * 2):
        if not running():
            return True
        time.sleep(0.5)
    return False


def ask(*a, env={}, before=(), t=70):
    """The engine's command as an agent runs it: with pipes, and words in the environment that are only for agents."""
    t0 = time.time()
    r = subprocess.run([*before, os.path.normpath(f"{APP}/tomada-mcp{X}"), "watch", *a], capture_output=True, text=True, encoding="utf8", errors="replace", timeout=t, cwd=FILMS, env=dict(os.environ, CLAUDECODE="1", **env))
    say(f"   {time.time() - t0:.1f} s, exit {r.returncode}:", (r.stdout + r.stderr).strip().replace("\n", " / ")[:700])
    return r


if "watch" in run(f"{APP}/tomada-mcp{X}", "--help"):
    say("== the engine's command")
    typist.front()
    r = ask("Moves.toma", "--at", "12")
    check("it opens the film, given from the folder it is run in", r.returncode == 0 and "Moves" in r.stdout and "0:12" in r.stdout)
    lost, _, is_front = typist.on(4)
    check("the app lives on, with the keyboard left alone and no editor", running() and bool(small()) and not editor() and not lost and is_front, f"{lost} {is_front} {windows()}")
    seen(small()); picture("by-command")
    if WIN:
        import psutil
        env = next(p for p in psutil.process_iter(["name"]) if p.info["name"] == "tomada-desktop.exe").environ()
        kept = "CLAUDECODE" in env, "PATH" in {k.upper() for k in env}, "LOCALAPPDATA" in env
    else:
        said = run("ps", "eww", "-o", "command=", "-p", run("pgrep", "-f", "Tomada.app/Contents/MacOS/tomada-desktop").split()[0])
        kept = "CLAUDECODE" in said, "PATH=" in said, "HOME=" in said
    check("the agent's own environment stays with the agent", kept == (False, True, True), str(kept))
    r = ask(FILM, "--at", "30")
    check("asked again it goes there", r.returncode == 0 and "0:30" in r.stdout)
    r = ask(OTHER)
    check("another film is refused in one sentence", r.returncode == 1 and "another film open" in r.stderr and not r.stdout)
    r = ask(f"{FILMS}/Not there.toma")
    check("a film that isn't there too", r.returncode == 1 and "no film" in r.stderr)
    press(small(), "Close the preview")
    check("closed, it ends", ends())
    said = [subprocess.Popen([os.path.normpath(f"{APP}/tomada-mcp{X}"), "watch", f], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, encoding="utf8") for f in (FILM, OTHER, FILM)]
    said = [(p.communicate(timeout=70)[0].strip(), p.returncode) for p in said]
    films = record().get("projects", [])
    if not WIN:
        n = run("pgrep", "-f", "Tomada.app/Contents/MacOS/tomada-desktop").split()
        check("one Tomada runs", len(n) == 1, str(n))
    check("three at once from nothing: each gets its own answer", sorted(c for _, c in said) in ([0, 0, 1], [0, 1, 1]) and len(films) == 1 and bool(small()) and not editor() and all("second" not in s for s, _ in said), json.dumps(said, ensure_ascii=False))
    press(small(), "Close the preview") if small() else None
    check("closed, it ends again", ends())
    codex = glob.glob(os.environ["RUNNER_TEMP"] + f"/codex/**/codex{X}", recursive=True)
    if check("Codex is here", bool(codex)):
        r = ask(FILM, before=(os.path.normpath(codex[0]), "sandbox", "--"))
        time.sleep(3)
        check("from Codex's sandbox: said, with the person's own line, and nothing is left unseen", (r.returncode == 1 and "PowerShell" in r.stderr + r.stdout or "Terminal" in r.stderr + r.stdout) and not running() or r.returncode == 0 and bool(small()), f"runs: {running()} {windows()}")
        if running():
            press(small(), "Close the preview") if small() else None
            ends()
    mark = HOME + "/app.json"
    os.rename(mark, mark + ".x")
    r = ask(FILM)
    check("an older app: said", r.returncode == 1 and "too old" in r.stderr and not running())
    os.rename(mark + ".x", mark)
if WIN:
    open(f"{OUT}/end", "w").close()
say("== the log")
print(log()[-6000:])
print(json.dumps(json.load(open(HOME + "/app.json", encoding="utf8"))))
print(bad, "failed")
sys.exit(bool(bad))
