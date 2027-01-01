"""film.py ENGINE OUT GLBS [frames...] : trial-0.10.0.toma, 20 s. The same 3D scene twice: 0 to 10 s in the film itself, 10 to 20 s in a scene of the film."""
import sys, pathlib, hashlib, time, shutil
sys.path.insert(0, str(pathlib.Path(__file__).parent))
from engine_smoke import Engine
engine, out, glbs = sys.argv[1], pathlib.Path(sys.argv[2]), pathlib.Path(sys.argv[3]); frames = list(map(int, sys.argv[4:])); out.mkdir(parents=True, exist_ok=True); N = "trial-0.10.0.toma"
names = ["dusk", "noon", "mist", "dawn"]
e = Engine(engine, out)
def call(tool, **a):
    r = e.request("tools/call", {"name": tool, "arguments": {"project": N, **a}})
    if r.get("isError"): sys.exit(f"{tool}: {r['content'][0]['text'][:1200]}")
    return r.get("structuredContent") or {}
if not (out / N).exists():
    call("project_create", width=1920, height=1080, frame_rate=30); rev = 0
    def edit(ops, **k):
        global rev; r = call("edit_apply", expected_revision=rev, ops=ops, **k); rev = r["revision"]; [print("note:", n) for n in r.get("notes", [])]
    for n in names: shutil.copy(glbs / f"print-{n}.glb", out / f"print-{n}.glb")
    got = {n: call("asset_import", path=f"print-{n}.glb", kind="model")["hash"] for n in names}
    for n in names: (out / f"print-{n}.glb").unlink()      # they are in the project now
    def text(id, t, size, x, y, color="#1b1b1b", font="DM Sans 700"): return {"op": "add_text", "id": id, "text": t, "font": font, "size_px": size, "x": x, "y": y, "align": "center", "color": color, "start": 0, "duration": 10}
    place = {"dusk": ([-2.5, 0, -1.3], [0, 32, 0]), "noon": ([-0.85, 0, -1.9], [0, 10, 0]), "mist": ([0.85, 0, -1.9], [0, -10, 0]), "dawn": ([2.5, 0, -1.3], [0, -32, 0])}
    prints = {n: {"model": got[n], "scale": 1.5, "at": at, "turn": turn} for n, (at, turn) in place.items()}
    glass = {"pane": {"shape": "box", "size": [1.5, 1.15, 0.05], "at": [-0.75, 0, -0.55], "turn": [0, 14, 0], "color": "#7dd3fc", "opacity": 0.3, "coat": 1, "rough": 0.05},
             "ball": {"shape": "ball", "size": [0.55, 0.55, 0.55], "at": [0.95, 0, -0.35], "color": "#fde68a", "opacity": 0.35, "coat": 1, "rough": 0.05}}
    lines = ["Four prints of 24 megapixels each,", "a pane and a ball of glass in front of them.", "This sheet lies on the table. It keeps its", "edges and its letters while the camera goes round."]
    room = [{"op": "add_vector", "id": "wall", "path": "M0 0H1920V1080H0Z", "fill": "#c3ccd4", "x": 0, "y": 0, "start": 0, "duration": 10}, {"op": "set_scene", "layer": "room", "scene": {"camera": {"eye": [-3.0, 1.7, 4.4], "at": [0, 0.45, -0.7], "fov": 41}, "ground": {"kind": "table", "size": 14, "color": "#e9e6df"}, "parts": {**prints, **glass}}},
        {"op": "set_layer", "layer": "room", "start": 0, "duration": 10},
        {"op": "set_keyframes", "layer": "room", "property": "scene", "param": "camera.eye", "keys": [{"at": 0, "value": [-3.0, 1.7, 4.4]}, {"at": 5, "value": [0.2, 1.15, 4.0], "ease": "smooth"}, {"at": 10, "value": [3.0, 2.3, 4.2], "ease": "smooth"}]},
        {"op": "add_vector", "id": "paper", "path": "M20 0H980Q1000 0 1000 20V480Q1000 500 980 500H20Q0 500 0 480V20Q0 0 20 0Z", "fill": "#ffffff", "x": 460, "y": 290, "start": 0, "duration": 10}, text("head", "On the table", 84, 960, 400)] + [text(f"l{i}", t, 38, 960, 490 + 62 * i, font="DM Sans 500") for i, t in enumerate(lines)] + [
        {"op": "group_range", "group": "page", "layers": ["paper", "head"] + [f"l{i}" for i in range(4)]},
        {"op": "set_group", "group": "page", "follow": {"scene": "room", "at": [0.05, 0.01, 0.75], "unit": 520, "turn": [-90, 0, 0]}}, {"op": "add_effect", "group": "page", "effect": "soft_shadow"},
        text("label", "24 megapixels", 54, 960, 540, "#b91c1c"), {"op": "set_layer", "layer": "label", "follow": {"scene": "room", "at": [-0.85, 1.1, -1.88]}}]
    for o in room:
        if o["op"] == "set_layer" and o["layer"] == "label": o["follow"]["unit"] = 300
    edit(room, label="The scene in the film itself")
    edit([{"op": "set_sequence", "id": "again", "name": "The same, inside a scene"}])
    edit(room, sequence="again", label="The same in a scene of the film")
    edit([{"op": "add_clip", "id": "again", "media": "sequence:again", "stream": "video", "track": 0, "start": 10, "duration": 10}])
    edit([{**text("where1", "1  in the film itself", 34, 300, 60, "#1b1b1b"), "duration": 10}, {**text("where2", "2  inside a scene of the film", 34, 300, 60, "#1b1b1b"), "start": 10}])
    print("made", (out / N).stat().st_size // 1_000_000, "MB", call("project_status").get("revision"))
for f in frames:
    t = time.time(); r = call("render_png", frame=f, output=f"frame-{f}.png", clean=True, overwrite=True); print(f, r["pixels_sha256"][:12], round(time.time() - t, 1), "s", flush=True)
