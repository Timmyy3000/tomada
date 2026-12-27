"""draft.py <folder of the programs> <work folder>: a long export of a 3D scene is refused with a time for a draft, and how long that draft really takes."""
import json, os, re, subprocess, sys, time

SECONDS = 4
BIN, WORK = (os.path.abspath(p) for p in sys.argv[1:3])
os.makedirs(WORK, exist_ok=True)
p = subprocess.Popen([BIN + "/tomada-mcp.exe", "--no-app", "--no-cache", "--root", WORK], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, encoding="utf8",
                     env=dict(os.environ, TOMADA_HOME=WORK + "/home", PATH=BIN + os.pathsep + os.environ["PATH"]))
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
    raise SystemExit("WRONG the engine ended")


def ask(tool, **a):
    r = rpc("tools/call", {"name": tool, "arguments": dict(a, project="draft.toma")})["result"]
    return bool(r.get("isError")), r["content"][0].get("text", ""), r.get("structuredContent")


def seconds(text):
    """The time after `it takes about`: 1 h 5 min, 6 min, 40 s."""
    m = re.search(r"it takes about (?:(\d+) h ?)?(?:(\d+) min)?(?:(\d+) s)?", text)
    return m and sum(int(v or 0) * n for v, n in zip(m.groups(), (3600, 60, 1)))


print("contract", rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "trial", "version": "1"}})["result"]["serverInfo"]["contract"])
p.stdin.write('{"jsonrpc": "2.0", "method": "notifications/initialized"}\n')
bad, said, _ = ask("project_create", width=1920, height=1080, frame_rate="30")
assert not bad, said
# Shapes and shadows cost the same in a draft, so a scene has to have many of them: a metal word and thirty balls.
parts = {"word": {"word": "TOMADA", "font": "DM Sans Bold", "metal": 1, "color": "#f2b84b", "size": [2.4, 0.6, 0.3]}}
parts.update({f"ball{n}": {"shape": "ball", "size": [0.25, 0.25, 0.25], "at": [n % 10 * 0.3 - 1.35, 0, 0.5 + n // 10 * 0.35], "color": "#2020e0"} for n in range(30)})
scene = {"camera": {"eye": [0, 1.2, 4], "at": [0, 0.4, 0]}, "ground": {"kind": "table"}, "parts": parts}
bad, said, _ = ask("edit_apply", expected_revision=ask("project_status")[2]["head_revision"], ops=[
    {"op": "set_scene", "layer": "a", "scene": scene}, {"op": "set_layer", "layer": "a", "start": 0, "duration": SECONDS},
    {"op": "set_keyframes", "layer": "a", "property": "scene", "param": "word.turn", "keys": [{"at": 0, "value": [0, 0, 0]}, {"at": SECONDS, "value": [0, 180, 0]}]}])
assert not bad, said
t = time.time()
bad, said, _ = ask("render_range", output="full.mp4", start=0, end=SECONDS)
print(f"asked for {time.time() - t:.0f} s:", said[:900])
named = seconds(said)
print("good " if bad and named else "WRONG", "the long export is refused, with a time for a draft:", named, "s")
wrong = not (bad and named)
t = time.time()
bad, said, _ = ask("render_range", output="draft.mp4", start=0, end=SECONDS, scale=0.33, minutes=0)
took = time.time() - t
size = os.path.getsize(WORK + "/draft.mp4") if os.path.exists(WORK + "/draft.mp4") else 0
print("good " if not bad and size else "WRONG", f"the draft is made: {took:.0f} s, {size} bytes", said[:300])
wrong = wrong or bad or not size
if named:
    # Named in whole minutes, rounded up: half as long is still a fair guess, twice as long is not.
    fair = took <= named * 1.5
    print("good " if fair else "WRONG", f"named {named} s, took {took:.0f} s: {took / named:.2f} times as long")
    wrong = wrong or not fair
p.stdin.close()
sys.exit(bool(wrong))
