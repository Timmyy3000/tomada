"""estimate.py <folder of the programs> <work folder> [seconds] [size]: on a real card, the time the engine names for an export and for a draft, and the times they really take.
A 3D scene with many parts over a moving video, which is what the estimate is for. Everything is made here and nothing of the person's is read."""
import json, os, re, subprocess, sys, threading, time

BIN, WORK = (os.path.abspath(p) for p in sys.argv[1:3])
SECONDS = int(sys.argv[3]) if len(sys.argv) > 3 else 40
W, H = map(int, (sys.argv[4] if len(sys.argv) > 4 else "1920x1080").split("x"))
os.makedirs(WORK + "/media", exist_ok=True)
subprocess.run([BIN + "/ffmpeg.exe", "-v", "error", "-y", "-f", "lavfi", "-i", f"testsrc2=s={W}x{H}:r=30", "-t", str(SECONDS), "-vf", "noise=alls=8:allf=t", "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p", WORK + "/media/one.mp4"], check=True)
p = subprocess.Popen([BIN + "/tomada-mcp.exe", "--no-app", "--no-cache", "--root", WORK], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, encoding="utf8", errors="replace",
                     env=dict(os.environ, TOMADA_HOME=WORK + "/home", TOMADA_TELEMETRY="0", TOMADA_TIMING="1", TOMADA_FFMPEG=BIN + "/ffmpeg.exe", TOMADA_FFPROBE=BIN + "/ffprobe.exe"))
told = []
threading.Thread(target=lambda: told.extend(l.rstrip() for l in p.stderr), daemon=True).start()
k = 0


def rpc(method, params):
    global k
    k += 1
    p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": k, "method": method, "params": params}) + "\n")
    p.stdin.flush()
    for line in p.stdout:
        r = json.loads(line)
        if r.get("id") == k:
            return r
    raise SystemExit("WRONG the engine ended:\n" + "\n".join(told[-15:]))


def ask(tool, **a):
    r = rpc("tools/call", {"name": tool, "arguments": dict(a, project="estimate.toma")})["result"]
    return bool(r.get("isError")), r["content"][0].get("text", ""), r.get("structuredContent") or {}


def seconds(text, after):
    m = re.search(after + r" about (?:(\d+) h ?)?(?:(\d+) min)?(?:(\d+) s)?", text)
    return m and sum(int(v or 0) * n for v, n in zip(m.groups(), (3600, 60, 1)))


def need(r):
    if r[0]:
        raise SystemExit("WRONG " + r[1][:600])
    return r[2]


rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "trial", "version": "1"}})
p.stdin.write('{"jsonrpc": "2.0", "method": "notifications/initialized"}\n')
need(ask("project_create", width=W, height=H, frame_rate="30"))
media = need(ask("media_import", path="media/one.mp4"))["hash"]
parts = {"word": {"word": "TOMADA", "font": "DM Sans Bold", "metal": 1, "color": "#f2b84b"}}
parts.update({f"ball{n}": {"shape": "ball", "size": [0.25, 0.25, 0.25], "at": [n % 10 * 0.3 - 1.35, 0, 0.5 + n // 10 * 0.35], "color": "#2020e0"} for n in range(30)})
need(ask("edit_apply", expected_revision=need(ask("project_status"))["head_revision"], ops=[
    {"op": "add_clip", "id": "one", "media": media, "stream": "video", "track": 0, "start": 0, "source_in": 0, "duration": SECONDS},
    {"op": "add_effect", "clip": "one", "id": "g", "effect": "grade"},
    {"op": "set_scene", "layer": "a", "scene": {"camera": {"eye": [0, 1.2, 4], "at": [0, 0.4, 0]}, "ground": {"kind": "table"}, "parts": parts}},
    {"op": "set_layer", "layer": "a", "start": 0, "duration": SECONDS},
    {"op": "set_keyframes", "layer": "a", "property": "scene", "param": "word.turn", "keys": [{"at": 0, "value": [0, 0, 0]}, {"at": SECONDS, "value": [0, 180, 0]}]}]))
# One frame first: the card that draws is named, and it must be the right one before anything long begins.
named = json.dumps(need(ask("render_png", frame=10, output="look.png", overwrite=True)).get("adapter", {}))
print("draws on", named, flush=True)
want = os.environ.get("TOMADA_ADAPTER", "")
if want.lower() not in named.lower():
    raise SystemExit(f"WRONG not on {want}: nothing further is drawn")

t = time.time()
bad, said, _ = ask("render_range", output="full.mp4", overwrite=True, minutes=1)
took = time.time() - t
film, draft = seconds(said, "would take"), seconds(said, "it takes")
print(f"asked with minutes 1, answered after {took:.0f} s:", said[:520] if bad else "made at once, so the estimate was under 1.5 min", flush=True)
for l in told:
    if "estimate" in l:
        print("   ", l[:260])
wrong = 0
for what, name, given in (("the film", film, {}), ("a draft", draft, {"scale": 0.33})):
    if bad or given:
        t = time.time()
        answer = need(ask("render_range", output=f"{'draft' if given else 'full'}.mp4", overwrite=True, minutes=0, **given))
        took = time.time() - t
    else:
        answer = {}
    size = os.path.getsize(f"{WORK}/{'draft' if given else 'full'}.mp4")
    line = f"{what}: took {took:.0f} s, {size} bytes, {answer.get('width', W)} x {answer.get('height', H)}"
    if name:
        fair = name / 3 <= took + 60 and took <= name * 1.5 + 5
        wrong += not fair
        line = ("good  " if fair else "WRONG ") + line + f"; named {name} s, that is {took / name:.2f} times as long"
    else:
        line = "NOTE  " + line + "; no time was named for it"
    print(line, flush=True)
planes = [l for l in told if "colours of videos" in l or "start a decoder for the card" in l]
print("the card and the colours:", *(planes[-3:] or ["nothing said"]), sep="\n    ")
p.stdin.close()
p.wait(60)
sys.exit(bool(wrong))
