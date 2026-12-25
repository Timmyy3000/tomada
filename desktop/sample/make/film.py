"""film.py <app folder> <parts folder> <out>: puts the sample film together with Tomada's own engine, has it listen once,
and then tries what the chat will be asked, in a copy, on a computer without the speech model."""
import json, os, re, shutil, subprocess, sys
APP, PARTS, OUT = map(os.path.abspath, sys.argv[1:4])
HOME = os.path.join(OUT, "Paper boat"); os.makedirs(HOME + "/media", exist_ok=True)
SCENES = ["harbour", "boat", "lighthouse", "evening"]; bad = 0
def say(*a): print(*a, flush=True)
def check(what, ok, more=""):
    global bad; bad += not ok; say("good " if ok else "WRONG", what, more)

class Engine:
    def __init__(self, root, file, models):
        self.file, self.k = file, 0
        env = dict(os.environ, TOMADA_HOME=OUT + "/home", TOMADA_MODELS=models, PATH=APP + os.pathsep + os.environ["PATH"])
        self.p = subprocess.Popen([APP + "/tomada-mcp.exe", "--no-app", "--root", root], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, encoding="utf-8", env=env)
        self.rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "Tomada", "version": "1"}}); self.say({"jsonrpc": "2.0", "method": "notifications/initialized"})
    def say(self, m): self.p.stdin.write(json.dumps(m) + "\n"); self.p.stdin.flush()
    def rpc(self, method, params):
        self.k += 1; self.say({"jsonrpc": "2.0", "id": self.k, "method": method, "params": params})
        while True:
            line = self.p.stdout.readline()
            if not line: raise SystemExit("the engine ended")
            r = json.loads(line)
            if r.get("id") == self.k: return r
    def ask(self, tool, **a):
        r = self.rpc("tools/call", {"name": tool, "arguments": dict(a, project=self.file)})["result"]
        return r.get("isError", False), r.get("structuredContent") or json.loads(r["content"][0]["text"])
    def call(self, tool, **a):
        wrong, r = self.ask(tool, **a)
        if wrong: raise SystemExit(f"{tool}: {json.dumps(r)[:900]}")
        return r
    def head(self): return self.call("project_status")["head_revision"]
    def edit(self, label, *ops): return self.call("edit_apply", expected_revision=self.head(), label=label, ops=list(ops))
    def end(self): t = self.call("project_status", detail="full")["state"]["timeline"]; return max(sum(map(frac, (c["start"], c["duration"]))) for c in t["clips"]), t
    def close(self): self.p.stdin.close(); self.p.wait(30)
def frac(x): n, _, m = str(x).partition("/"); return int(n) / int(m or 1)

for s in SCENES: shutil.copy(f"{PARTS}/{s}.mp4", HOME + "/media/")
shutil.copy(PARTS + "/music.m4a", HOME + "/media/guitar and waves.m4a")
lengths = json.load(open(PARTS + "/lengths.json"))
models = OUT + "/models"; os.makedirs(models, exist_ok=True); none = OUT + "/no-models"; os.makedirs(none, exist_ok=True)
e = Engine(HOME, "Paper boat.toma", models)
e.call("project_create", width=1920, height=1080, frame_rate="30")
hashes = {s: e.call("media_import", path=f"media/{s}.mp4")["hash"] for s in SCENES}; music = e.call("media_import", path="media/guitar and waves.m4a")["hash"]; font = e.call("asset_import", path="DM Sans 700", kind="font")["hash"]
ops, at = [{"op": "set_project_name", "name": "Paper boat"}], 0
for s in SCENES:
    n = round(lengths[s] * 30); ops.append({"op": "add_clip", "id": s, "media": hashes[s], "stream": "video", "track": 0, "start": f"{at}/30", "source_in": 0, "duration": f"{n}/30", "sound": 0}); at += n
ops += [{"op": "add_clip", "id": "music", "media": music, "stream": "audio", "track": 1, "start": 0, "source_in": 0, "duration": f"{at}/30"}, {"op": "set_clip_gain", "clip": "music", "gain_db": -10}, {"op": "set_fade", "clip": "music", "fade_out": 2},
        {"op": "add_text", "id": "title", "text": "Paper boat", "font": font, "size_px": 150, "x": 960, "y": 330, "align": "center", "color": "#1f4e66", "start": 0, "duration": 4}]
e.edit("The sample film", *ops); say("the film is", round(e.end()[0], 2), "s long")
for s in SCENES:
    wrong, r = e.ask("transcribe", media=hashes[s])
    if wrong:
        phrase = re.search(r'download: \\*"([^"\\]+)\\*"', json.dumps(r)); say("the model:", json.dumps(r)[:300])
        r = e.call("transcribe", media=hashes[s], download=phrase.group(1))
    say(s, [w[:4] + w[4:] for w in r["said"][0]["words"]])

e.close()

# Someone else's computer: another folder, no model, no network needed.
copy = os.path.join(OUT, "copy"); shutil.copytree(HOME, copy)
e = Engine(copy, "Paper boat.toma", none); before, _ = e.end()
wrong, r = e.ask("transcribe"); check("the words are there without the model", not wrong and r.get("not_transcribed") == ["guitar and waves.m4a"], json.dumps(r)[:200])
wrong, r = e.ask("speech_tighten", expected_revision=e.head(), list=True); say("would go:", r.get("summary"), json.dumps([o[:3] for o in r.get("out", [])]), "left:", json.dumps(r.get("left"))); check("both ums go, and nothing is left", sum(o[0] != "pause" for o in r.get("out", [])) == 2 and not r.get("left"))
wrong, r = e.ask("speech_tighten", expected_revision=e.head()); check("pauses and ums are cut without the model", not wrong, json.dumps(r)[:300])
after, t = e.end(); check("the film is clearly shorter", after < before - 5, f"{before:.1f} s -> {after:.1f} s, {len([c for c in t['clips'] if c['stream'] == 'video'])} pictures")
wrong, r = e.ask("captions_make", expected_revision=e.head()); lines = [l for c in r.get("cues", []) for l in [c[3]]]; whole = " ".join(lines).replace("\n", " "); check("every sentence begins with a capital", not re.search(r"[.!?] [a-z]", whole) and whole[:1].isupper(), whole); check("captions are made without the model", not wrong, json.dumps(r, ensure_ascii=False)[:900])
os.makedirs(copy + "/exports", exist_ok=True)
for f, name in ((60, "title"), (240, "middle")): e.call("render_png", frame=f, output=f"exports/{name}.png", overwrite=True)
e.call("render_png", frame=30, output="exports/with-captions.png", overwrite=True)
r = e.call("render_range", start=0, end=t and str(t["clips"][0]["start"]) and f"{int(after * 30)}/30", output="exports/after.mp4", overwrite=True); e.close()
# How it is when it is opened: for the people who say yes to it, and for its picture on the first start.
first = os.path.join(OUT, "first"); shutil.copytree(HOME, first, ignore=shutil.ignore_patterns(".tomada-cache")); os.makedirs(first + "/exports", exist_ok=True)
e = Engine(first, "Paper boat.toma", none); e.call("render_range", start=0, end=f"{at}/30", output="exports/as-it-comes.mp4", overwrite=True); e.call("render_png", frame=60, output="exports/picture.png", overwrite=True); e.close()
shutil.rmtree(HOME + "/.tomada-cache", ignore_errors=True)
size = sum(os.path.getsize(os.path.join(d, f)) for d, _, fs in os.walk(HOME) for f in fs); say("the whole sample:", size, "bytes", sorted(os.path.relpath(os.path.join(d, f), HOME) for d, _, fs in os.walk(HOME) for f in fs))
# The title is there from the first picture on: whoever has it changed at the start of the film sees it. Twice as large, as the last sentence may make it:
e = Engine(first, "Paper boat.toma", none); e.edit("Larger", {"op": "remove_layer", "id": "title"}, {"op": "add_text", "id": "title-2", "text": "Paper boat", "font": font, "size_px": 300, "x": 960, "y": 330, "align": "center", "color": "#c8352b", "start": 0, "duration": 4})
e.call("render_png", frame=0, output="exports/title-larger.png", overwrite=True); e.call("render_png", frame=110, output="exports/title-larger-late.png", overwrite=True); e.close()
say(bad, "wrong"); sys.exit(bad > 0)
