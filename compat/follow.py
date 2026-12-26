"""The label that follows a point: what the engine says, where the keys put it, and its pictures."""
import json, os, re, shutil, sys
src = open("compat/compat.py", encoding="utf8").read()
exec(src[: src.index("# name: what is done")])
os.makedirs("C:/out", exist_ok=True)
e = Engine(NEW, "make")
for name, x, y, at in (("line", 200, 150, 1), ("clock", 30, 12, 1), ("checks", 520, 250, 1)):
    f = f"follow-{name}.toma"
    e.call("project_create", f, width=640, height=360, frame_rate="30")
    m = e.call("media_import", f, path="media/one.mp4")["hash"]
    e.edit(f, {"op": "add_clip", "id": "one", "media": m, "stream": "video", "start": 0, "duration": 8, "sound": True}, LABEL)
    head = e.call("project_status", f)["head_revision"]
    got, why = e.ask("edit_apply", f, expected_revision=head, ops=[{"op": "set_layer", "layer": "label", "follow": {"clip": "one", "x": x, "y": y, "at": at}}])
    print("CASE", name, "|", why[:500] if got is None else json.dumps(got.get("notes"))[:900])
    if got is None:
        continue
    s = json.dumps(e.call("project_status", f, detail="full")["state"])
    i = s.find('"keys"')
    print("  KEYS", s[i : i + 700])
    for n in (0, 15, 30, 60, 120):
        e.call("render_png", f, frame=n, output=f"{name}-{n}.png", overwrite=True)
        shutil.copy(f"{WORK}/{name}-{n}.png", f"C:/out/{name}-{n}.png")
e.close()
