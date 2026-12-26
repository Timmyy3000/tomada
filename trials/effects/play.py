"""Play tool calls to Tomada's engine as an agent sends them, and keep what it answered.

    python play.py <tomada-mcp> <workspace> <calls.json> <said.json>

calls.json is a list of {"tool", "args", "keep"?: {"name": "field"}}. "$name" anywhere in later args stands for what was kept, "$rev" for the newest revision.
"""
import json, pathlib, subprocess, sys, time

engine, root, calls, said = sys.argv[1:]
p = subprocess.Popen([engine, "--root", root, "--no-app"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, encoding="utf-8")
n, kept, out, bad = 0, {"rev": 0}, [], 0


def ask(method, params):
    global n
    n += 1
    p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": n, "method": method, "params": params}) + "\n"); p.stdin.flush()
    while True:
        line = p.stdout.readline()
        if not line: sys.exit("the engine ended")
        a = json.loads(line)
        if a.get("id") == n: return a.get("result") or {"isError": True, "content": a.get("error")}


def filled(v):
    if isinstance(v, dict): return {k: filled(x) for k, x in v.items()}
    if isinstance(v, list): return [filled(x) for x in v]
    return kept[v[1:]] if isinstance(v, str) and v.startswith("$") else v


ask("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "effects-trial", "version": "0"}})
for c in json.loads(pathlib.Path(calls).read_text(encoding="utf-8")):
    began = time.time(); a = ask("tools/call", {"name": c["tool"], "arguments": filled(c.get("args", {}))})
    r = a.get("structuredContent") or a.get("content"); failed = bool(a.get("isError")); bad += failed
    if isinstance(r, dict):
        if isinstance(r.get("revision"), int): kept["rev"] = r["revision"]
        for name, field in c.get("keep", {}).items(): kept[name] = r.get(field)
    text = json.dumps(r)
    out.append({"tool": c["tool"], "s": round(time.time() - began, 2), "refused": failed, "said": r if len(text) < 6000 else text[:6000]})
    print(("REFUSED " if failed else "ok ") + c["tool"], out[-1]["s"], "s", text[:900 if failed else 300], flush=True)
pathlib.Path(said).write_text(json.dumps(out, indent=1)); p.stdin.close(); p.wait(); print("refused:", bad)
