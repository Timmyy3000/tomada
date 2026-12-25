"""pick.py <engine> <out>: has Tomada listen to every recording, and takes the first of each scene whose um it would cut."""
import glob, json, os, re, shutil, subprocess, sys, wave
ENGINE, OUT = sys.argv[1], os.path.abspath(sys.argv[2]); T = OUT + "/tries"
p = subprocess.Popen([ENGINE, "--no-app", "--root", T], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, encoding="utf-8", env=dict(os.environ, TOMADA_HOME=OUT + "/home", TOMADA_MODELS=OUT + "/models", PATH=os.path.dirname(os.path.abspath(ENGINE)) + os.pathsep + os.environ["PATH"])); os.makedirs(OUT + "/models", exist_ok=True); k = 0
def rpc(method, params):
    global k; k += 1; p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": k, "method": method, "params": params}) + "\n"); p.stdin.flush()
    while True:
        r = json.loads(p.stdout.readline())
        if r.get("id") == k: return r
def ask(tool, file, **a): r = rpc("tools/call", {"name": tool, "arguments": dict(a, project=file)}); assert "result" in r, r; r = r["result"]; return r.get("isError", False), r.get("structuredContent") or json.loads(r["content"][0]["text"])
rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "Tomada", "version": "1"}}); p.stdin.write('{"jsonrpc":"2.0","method":"notifications/initialized"}\n')
lengths = {}
for scene in ("harbour", "boat", "lighthouse", "evening"):
    for f in sorted(glob.glob(f"{T}/{scene}-*.wav")):
        name = os.path.basename(f); w = wave.open(f); frames = round(w.getnframes() / w.getframerate() * 30); file = name[:-4] + ".toma"
        ask("project_create", file, width=1920, height=1080, frame_rate="30"); wrong, m = ask("media_import", file, path=name); assert not wrong, m
        wrong, r = ask("edit_apply", file, expected_revision=ask("project_status", file)[1]["head_revision"], ops=[{"op": "add_clip", "id": "v", "media": m["hash"], "stream": "audio", "track": 0, "start": 0, "source_in": 0, "duration": f"{frames}/30"}]); assert not wrong, r
        wrong, r = ask("transcribe", file, media=m["hash"])
        if wrong: phrase = re.search(r'download: \\*"([^"\\]+)\\*"', json.dumps(r)).group(1); wrong, r = ask("transcribe", file, media=m["hash"], download=phrase); assert not wrong, r
        wrong, r = ask("speech_tighten", file, expected_revision=ask("project_status", file)[1]["head_revision"], list=True); assert not wrong, r
        words = [w[0] for w in ask("transcribe", file, media=m["hash"])[1]["said"][0]["words"]]
        # Once the um is cut, nothing says any more that a sentence began with it: the next word has to have a capital of its own.
        small = [b for a, b in zip(words, words[1:]) if a.strip(".,").lower() in ("um", "uh") and b[0].islower()]
        ums = [o for o in r.get("out", []) if o[0] != "pause"]; ok = scene in ("boat", "evening") or (ums and not r.get("left") and not small); print(name, "takes it out" if ok else "leaves it", json.dumps(r.get("left")), small, flush=True)
        if ok: shutil.copy(f, f"{OUT}/{scene}.wav"); lengths[scene] = frames / 30; print("   ", scene, "says:", " ".join(words), flush=True); break
    else: raise SystemExit("no recording of " + scene + " will do")
json.dump(lengths, open(OUT + "/lengths.json", "w")); p.stdin.close()
