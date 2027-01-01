"""compat.py <folder of the new programs> <folder of the public 0.9.1> <work folder>: which new things make a film the older Tomada refuses, and that it leaves such a film as it was."""
import hashlib, json, os, subprocess, sys

NEW, OLD, WORK = (os.path.abspath(p) for p in sys.argv[1:4])
os.makedirs(WORK + "/media", exist_ok=True)
bad = 0


class Engine:
    def __init__(self, programs, name):
        self.k = 0
        env = dict(os.environ, TOMADA_HOME=f"{WORK}/home-{name}", PATH=programs + os.pathsep + os.environ["PATH"])
        self.p = subprocess.Popen([programs + "/tomada-mcp.exe", "--no-app", "--no-cache", "--root", WORK], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, encoding="utf8", env=env)
        self.contract = self.rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "trial", "version": "1"}})["result"]["serverInfo"]["contract"]
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def send(self, m):
        self.p.stdin.write(json.dumps(m) + "\n")
        self.p.stdin.flush()

    def rpc(self, method, params):
        self.k += 1
        self.send({"jsonrpc": "2.0", "id": self.k, "method": method, "params": params})
        while True:
            line = self.p.stdout.readline()
            if not line:
                raise SystemExit("the engine ended")
            r = json.loads(line)
            if r.get("id") == self.k:
                return r

    def ask(self, tool, film, **a):
        r = self.rpc("tools/call", {"name": tool, "arguments": dict(a, project=film)})["result"]
        said = r["content"][0].get("text", "")
        if r.get("isError"):
            return None, said
        return r.get("structuredContent") or (json.loads(said) if said[:1] in "[{" else {}), ""

    def call(self, tool, film, **a):
        got, why = self.ask(tool, film, **a)
        if got is None:
            raise RuntimeError(f"{tool}: {why[:500]}")
        return got

    def edit(self, film, *ops):
        return self.call("edit_apply", film, expected_revision=self.call("project_status", film)["head_revision"], ops=list(ops))

    def close(self):
        self.p.stdin.close()
        self.p.wait(30)


def sums(film):
    return {x: hashlib.sha256(open(WORK + "/" + film + x, "rb").read()).hexdigest() for x in ("", "-wal") if os.path.exists(WORK + "/" + film + x) and os.path.getsize(WORK + "/" + film + x)}


def likeness(a, b):
    r = subprocess.run([NEW + "/ffmpeg.exe", "-hide_banner", "-i", a, "-i", b, "-lavfi", "psnr", "-f", "null", "-"], capture_output=True, text=True).stderr
    return "as the new one draws it, " + next((w for w in r.split() if w.startswith("average:")), "not compared")


def ff(*a):
    subprocess.run([NEW + "/ffmpeg.exe", "-v", "error", "-y", *a], check=True)


ff("-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=8", "-f", "lavfi", "-i", "sine=f=330:d=8", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", WORK + "/media/one.mp4")
ff("-f", "lavfi", "-i", "mandelbrot=s=640x360:r=30", "-t", "8", "-c:v", "libx264", "-pix_fmt", "yuv420p", WORK + "/media/two.mp4")
LABEL = {"op": "add_text", "id": "label", "text": "Label", "font": "DM Sans 700", "size_px": 40, "x": 200, "y": 120, "start": 0, "duration": 5}


def replaced(e, f):
    take = e.call("media_import", f, path="media/two.mp4")["hash"]
    e.edit(f, {"op": "replace_media", "clip": "one", "media": take})


SVG = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 300"><g id="arm"><path id="hand" fill="#c33" d="M140 130L190 130L190 150L140 150Z"/></g><path fill="#36c" d="M60 60L140 60L140 220L60 220Z"/></svg>'
CUE = {"op": "add_cue", "id": "c1", "start": 1, "end": 3, "text": "Welcome back"}


def figure(e, f, *more):
    open(WORK + "/pip.svg", "w").write(SVG)
    h = e.call("asset_import", f, path="pip.svg", kind="svg")["hash"]
    e.edit(f, {"op": "add_vector", "id": "pip", "svg": h, "x": 200, "y": 40, "start": 0, "duration": 5}, *more)


def glb(file):
    """A model of two triangles, each with a material of its own."""
    import struct
    points = [0, 0, 0, 1, 0, 0, 0, 1, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0]
    data = struct.pack("<18f", *points)
    prim = lambda i: {"attributes": {"POSITION": i}, "material": i}
    j = {"asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}], "meshes": [{"primitives": [prim(0), prim(1)]}],
         "materials": [{"name": n, "doubleSided": True, "pbrMetallicRoughness": {"baseColorFactor": c}} for n, c in (("Left", [1, 0, 0, 1]), ("Right", [0, 1, 0, 1]))],
         "accessors": [{"bufferView": 0, "byteOffset": 36 * i, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0]} for i in (0, 1)],
         "bufferViews": [{"buffer": 0, "byteLength": len(data)}], "buffers": [{"byteLength": len(data)}]}
    text = json.dumps(j).encode()
    text += b" " * (-len(text) % 4)
    open(file, "wb").write(struct.pack("<III", 0x46546C67, 2, 28 + len(text) + len(data)) + struct.pack("<II", len(text), 0x4E4F534A) + text + struct.pack("<II", len(data), 0x004E4942) + data)


def model(e, f, **more):
    glb(WORK + "/two.glb")
    h = e.call("asset_import", f, path="two.glb", kind="model")["hash"]
    e.edit(f, {"op": "set_scene", "layer": "thing", "scene": {"parts": {"tile": {"model": h, **more}}}}, {"op": "set_layer", "layer": "thing", "start": 0, "duration": 5})


def screen(e, f):
    take = e.call("media_import", f, path="media/two.mp4")["hash"]
    e.edit(f, {"op": "set_scene", "layer": "ad", "scene": {"parts": {"screen": {"shape": "box", "size": [1.6, 0.9, 0.05], "glow": 1, "video": {"media": take}}}}}, {"op": "set_layer", "layer": "ad", "start": 0, "duration": 5})


def screens(e, f):
    """Six videos on one scene: 0.9.7 had room for four."""
    take = e.call("media_import", f, path="media/two.mp4")["hash"]
    parts = {f"s{i}": {"shape": "box", "size": [1.6, 0.9, 0.05], "at": [i % 3 * 1.8, i // 3 * 1.1, 0], "glow": 1, "video": {"media": take}} for i in range(6)}
    e.edit(f, {"op": "set_scene", "layer": "wall", "scene": {"parts": parts}}, {"op": "set_layer", "layer": "wall", "start": 0, "duration": 5})


def crowd(e, f):
    """64 small balls: more triangles than 0.9.7 had room for, as it counted them."""
    parts = {f"b{i}": {"shape": "ball", "scale": 0.1, "color": "#cc3322", "at": [i % 8 * 0.3, i // 8 * 0.3, 0]} for i in range(64)}
    e.edit(f, {"op": "set_scene", "layer": "crowd", "scene": {"parts": parts}}, {"op": "set_layer", "layer": "crowd", "start": 0, "duration": 5})


FX = """/* tomada effect
{ "name": "far_floor", "version": "1.0.0", "description": "A floor.", "use_when": "Below a scene.", "fails_when": "Alone.", "kind": "generator", "inputs": ["camera"] }
*/
fn effect(uv: vec2f) -> vec4f { let way = ray(uv); return vec4f(0.2, 0.3, 0.2, 1.0) * select(0.0, 1.0, way.y < 0.0); }
"""


def follows(e, f):
    """An effect that follows the camera of a 3D scene."""
    e.call("effect_create", f, source=FX)
    e.edit(f, {"op": "set_scene", "layer": "things", "scene": {"parts": {"ball": {"shape": "ball", "size": [1, 1, 1], "color": "#cc3322"}}}}, {"op": "set_layer", "layer": "things", "start": 0, "duration": 5}, {"op": "add_vector", "id": "floor", "effect": "far_floor", "follow": "things", "index": 0, "start": 0, "duration": 5})


def photographs(e, f):
    """41 of 1800 by 1200 on one wall: more than 0.9.8 had room for."""
    parts = {}
    for i in range(41):
        ff("-f", "lavfi", "-i", f"color=0x{i * 5:02x}40{255 - i * 5:02x}:s=1800x1200", "-frames:v", "1", f"{WORK}/ph{i}.png")
        parts[f"p{i}"] = {"shape": "box", "size": [0.9, 0.6, 0.02], "round": 0, "at": [i % 9 - 4, i // 9 * 0.7, 0], "picture": e.call("asset_import", f, path=f"ph{i}.png", kind="image")["hash"]}
    e.edit(f, {"op": "set_scene", "layer": "wall", "scene": {"camera": {"eye": [0, 1.6, 11], "at": [0, 1.6, 0], "fov": 40}, "parts": parts}}, {"op": "set_layer", "layer": "wall", "start": 0, "duration": 5})


def on_top(e, f):
    """A picture on the top of a box and nowhere else."""
    ff("-f", "lavfi", "-i", "color=red:s=200x200", "-frames:v", "1", f"{WORK}/top.png")
    e.edit(f, {"op": "set_scene", "layer": "s", "scene": {"parts": {"table": {"shape": "box", "size": [1, 0.2, 1], "side": "top", "picture": e.call("asset_import", f, path="top.png", kind="image")["hash"]}}}}, {"op": "set_layer", "layer": "s", "start": 0, "duration": 5})


def holds(e, f, group=False):
    """A label, or a group with one, at a point of a 3D scene."""
    e.edit(f, dict(LABEL, **({"group": "tag"} if group else {})), {"op": "set_scene", "layer": "things", "scene": {"parts": {"ball": {"shape": "ball", "size": [1, 1, 1], "color": "#cc3322"}}}}, {"op": "set_layer", "layer": "things", "start": 0, "duration": 5})
    e.edit(f, {"op": "set_group", "group": "tag", "follow": {"scene": "things", "at": [0, 1, 0]}} if group else {"op": "set_layer", "layer": "label", "follow": {"scene": "things", "at": [0, 1, 0]}})


def scene_of_film(e, f):
    e.edit(f, {"op": "set_sequence", "id": "s1", "name": "One"}, {"op": "add_clip", "id": "shown", "media": "sequence:s1", "stream": "video", "track": 1, "start": 0, "duration": 2})
def lies(e, f):
    e.edit(f, {"op": "set_scene", "layer": "s", "scene": {"parts": {"b": {"shape": "box", "size": [1, 1, 1], "color": "#c02020"}}}}); e.edit(f, LABEL)
    e.edit(f, {"op": "set_layer", "layer": "label", "follow": {"scene": "s", "at": [0, 0.01, 1], "turn": [-90, 0, 0]}})
def smooth(e, f):
    """An effect that asks for smooth lines: the older one opens the film, edits it and draws no picture with it."""
    e.call("effect_create", f, source=FX.replace("far_floor", "smooth_floor").replace('"inputs": ["camera"]', '"inputs": [], "samples": 4').replace("let way = ray(uv); ", "").replace("way.y < 0.0", "uv.y > 0.5"))
    e.edit(f, {"op": "add_vector", "id": "floor", "effect": "smooth_floor", "start": 0, "duration": 5})


# The older one opens a film with these and can't draw the picture they are in; it says that it is too old for that.
UNDRAWN = ()  # 0.9.11 draws smooth lines itself


def asked(e, f):
    """Two edits for one request, taken back together from the next one."""
    def call(request, tool, **a):
        r = e.rpc("tools/call", {"name": tool, "arguments": dict(a, project=f), "_meta": {"tomada/request": request}})["result"]
        if r.get("isError"):
            raise RuntimeError(f"{tool}: {r['content'][0]['text'][:500]}")
        return r.get("structuredContent") or json.loads(r["content"][0]["text"])
    head = lambda: e.call("project_status", f)["head_revision"]
    call("chat-1", "edit_apply", expected_revision=head(), ops=[LABEL])
    call("chat-1", "edit_apply", expected_revision=head(), ops=[dict(LABEL, id="two", y=250)])
    undone = call("chat-2", "edit_undo", expected_revision=head())
    print("   undone together:", json.dumps(undone.get("undone"))[:300])
    if len(undone.get("undone") or []) != 2:
        raise RuntimeError("the request was not undone as a whole")


def from_file(e, f):
    """Two edits that a script wrote."""
    json.dump([LABEL, dict(LABEL, id="two", y=250)], open(WORK + "/ops.json", "w"))
    e.call("edit_apply", f, expected_revision=e.call("project_status", f)["head_revision"], ops_file="ops.json")
    if len(e.call("project_status", f, detail="full")["state"]["layers"]) != 2:
        raise RuntimeError("the two edits of the file are not in the film")


def version(e, f, main=False, own=True):
    """Another version with a title and an edit of its own, and perhaps the main one made like it."""
    head = lambda: e.call("project_status", f)["head_revision"]
    first = head()
    if not own:
        e.edit(f, LABEL)
    e.call("branch_create", f, name="shorter", revision=first, title="Shorter opening")
    if own:
        e.call("edit_apply", f, branch="shorter", expected_revision=first, ops=[LABEL])
    e.call("branch_title", f, name="main", title="The long one")
    if main:
        e.call("branch_to_main", f, name="shorter", expected_revision=head())


def many_keys(e, f, rows):
    """A drawing of four parts, each turned in every frame, from a table."""
    open(WORK + "/four.svg", "w").write('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 400 100">' + "".join(f'<path id="j{i}" d="M{i * 100} 0H{i * 100 + 60}V60H{i * 100}Z" fill="#ff8800"/>' for i in range(4)) + "</svg>")
    open(WORK + "/t.csv", "w").write("frame,j0.rotation,j1.rotation,j2.rotation,j3.rotation\n" + "".join(f"{i},{i % 360},{-i % 360},{i / 2 % 360},{i / 3 % 360}\n" for i in range(rows)))
    h = e.call("asset_import", f, path="four.svg", kind="svg")["hash"]
    e.edit(f, {"op": "add_vector", "id": "d", "svg": h, "x": 20, "y": 20})
    e.edit(f, {"op": "load_keys", "layer": "d", "file": "t.csv", "fps": 24})


def many_pictures(e, f):
    """Seven pictures of noise, about 11 MB each, on one scene."""
    parts = {}
    for i in range(7):
        subprocess.run([NEW + "/ffmpeg.exe", "-v", "error", "-y", "-f", "lavfi", "-i", f"color=black:s=1920x1920,format=rgb24,noise=alls=100:allf=t:all_seed={i + 1}", "-frames:v", "1", f"{WORK}/noise{i}.png"], check=True)
        h = e.call("asset_import", f, path=f"noise{i}.png", kind="image")["hash"]
        parts[f"p{i}"] = {"shape": "box", "size": [1, 1, 0.05], "at": [i - 3, 0, 0], "picture": h}
    e.edit(f, {"op": "set_scene", "layer": "wall", "scene": {"parts": parts}}, {"op": "set_layer", "layer": "wall", "start": 0, "duration": 5})


# name: what is done to a film that has the clip `one`. What is expected of the older Tomada: False, it refuses.
CASES = {
    "nothing new": (True, lambda e, f: e.edit(f, LABEL)),
    "speed ramp": (True, lambda e, f: e.edit(f, {"op": "set_speed", "clip": "one", "speed": "1/2", "at": 3, "duration": 1})),
    "moment": (True, lambda e, f: (e.edit(f, {"op": "set_moment", "id": "boom", "at": 2}), e.edit(f, dict(LABEL, start={"moment": "boom"}, duration=1)))),
    "blend": (True, lambda e, f: (e.edit(f, LABEL), e.edit(f, {"op": "set_layer", "layer": "label", "blend": "add"}))),
    "follow": (True, lambda e, f: (e.edit(f, LABEL), e.edit(f, {"op": "set_layer", "layer": "label", "follow": {"clip": "one", "x": 200, "y": 150, "at": 1}}))),
    "3D scene": (True, lambda e, f: e.edit(f, {"op": "set_scene", "layer": "thing", "scene": {"parts": {"ball": {"shape": "ball", "size": [1, 1, 1], "color": "#cc3322"}}}}, {"op": "set_layer", "layer": "thing", "start": 0, "duration": 5})),
    "drawing without joints": (True, figure),
    "character": (True, lambda e, f: figure(e, f, {"op": "set_figure", "layer": "pip", "parts": {"arm": {"pivot": {"x": 140, "y": 130}}}, "poses": {"up": {"arm": {"rotation": -90}}}}, {"op": "set_keyframes", "layer": "pip", "property": "pose", "keys": [{"at": 0, "value": "rest"}, {"at": 1, "value": "up"}]})),
    "captions by hand": (True, lambda e, f: e.edit(f, CUE)),
    "captions with the times of their words, as captions_make stores them": (True, lambda e, f: e.edit(f, dict(CUE, words=["0", "1/2"]))),
    "captions by hand, as the app sends them": (True, lambda e, f: e.edit(f, {"op": "set_captions", "captions": {"style": {"size": 40}, "cues": [{"id": "c1", "start": 1, "end": 3, "text": "Welcome back"}]}})),
    "caption look": (True, lambda e, f: e.edit(f, CUE, {"op": "set_caption_style", "look": "box"})),
    "captions anywhere": (True, lambda e, f: e.edit(f, CUE, {"op": "set_caption_style", "position": {"x": 320, "y": 120}})),
    "a layer that is only an effect": (True, lambda e, f: e.edit(f, {"op": "add_vector", "id": "burst", "effect": "sparks", "start": 1, "duration": 2})),
    "green_screen on a clip": (True, lambda e, f: e.edit(f, {"op": "add_effect", "clip": "one", "effect": "green_screen", "id": "key"})),
    "grade on a clip": (True, lambda e, f: e.edit(f, {"op": "add_effect", "clip": "one", "effect": "grade", "id": "look", "params": {"shadows": "#5f7f90"}})),
    "replace_media": (True, replaced),
    # Since 0.9.0.
    "a made sound": (True, lambda e, f: e.edit(f, {"op": "set_sound", "id": "hit", "sound": "impact", "track": 2, "start": 3})),
    "a 3D model as it is": (True, model),
    "a colour for one material": (True, lambda e, f: model(e, f, materials={"Left": {"color": "#1d4ed8"}})),
    "a video in a 3D scene": (True, screen),
    "sparks on a floor": (True, lambda e, f: e.edit(f, {"op": "add_vector", "id": "burst", "effect": "sparks", "start": 1, "duration": 2, "params": {"ground": 0.8}})),
    "green screen with a shade": (True, lambda e, f: e.edit(f, {"op": "add_effect", "clip": "one", "effect": "green_screen", "id": "key", "params": {"shade": 0.5}})),
    "a sound through a phone": (True, lambda e, f: e.edit(f, {"op": "add_effect", "clip": "one-sound", "effect": "phone", "id": "far"})),
    # Since 0.9.1.
    "a graph": (True, lambda e, f: e.edit(f, {"op": "set_plot", "group": "wave", "y": "sin(x)", "x": [0, "2*pi"], "start": 1, "draw": 3})),
    "a graph with another formula": (True, lambda e, f: (e.edit(f, {"op": "set_plot", "group": "wave", "y": "sin(x)", "start": 1}), e.edit(f, {"op": "set_plot", "group": "wave", "y": "sqrt(x)"}))),
    "a whole request undone": (True, asked),
    "a layer that ends on a moment": (True, lambda e, f: (e.edit(f, {"op": "set_moment", "id": "boom", "at": 3}), e.edit(f, {k: v for k, v in dict(LABEL, end={"moment": "boom"}).items() if k != "duration"}))),
    "edits from a file": (True, from_file),
    "another version, with a title and an edit": (True, version),
    "another version used as the main one": (True, lambda e, f: version(e, f, main=True)),
    # For 0.9.8. Left out, and said so, where the new engine doesn't have it yet.
    "a text whose colour changes": (True, lambda e, f: (e.edit(f, LABEL), e.edit(f, {"op": "set_keyframes", "layer": "label", "property": "color", "keys": [{"at": 0, "value": "#ffffff"}, {"at": 1, "value": "#ff8800"}]}))),
    "a drawing whose fill changes": (True, lambda e, f: (e.edit(f, {"op": "add_vector", "id": "bar", "path": "M0 0H400V80H0Z", "fill": "#ff0000", "start": 0, "duration": 5}), e.edit(f, {"op": "set_keyframes", "layer": "bar", "property": "fill", "keys": [{"at": 0, "value": "#ff0000"}, {"at": 1, "value": "#0000ff"}]}))),
    "copies of a part in a 3D scene": (True, lambda e, f: e.edit(f, {"op": "set_scene", "layer": "s", "scene": {"parts": {"dot": {"shape": "box", "size": [0.2, 0.2, 0.2], "copies": {"grid": {"count": [10, 5, 1], "step": [0.3, 0.3, 0.3]}}}}}}, {"op": "set_layer", "layer": "s", "start": 0, "duration": 5})),
    "a camera that is rolled": (True, lambda e, f: e.edit(f, {"op": "set_scene", "layer": "s", "scene": {"camera": {"eye": [0, 5, 7], "at": [0, 0, 0], "roll": 90}, "parts": {"road": {"shape": "box", "size": [2.2, 0.05, 9]}}}}, {"op": "set_layer", "layer": "s", "start": 0, "duration": 5})),
    "six videos in a 3D scene": (True, screens),
    "64 small balls in a 3D scene": (True, crowd),
    "a text of several lines": (True, lambda e, f: (e.edit(f, LABEL), e.edit(f, {"op": "update_text", "id": "label", "text": "a\nb"}))),
    "a layer that was moved in the order": (True, lambda e, f: (e.edit(f, LABEL), e.edit(f, dict(LABEL, id="two", y=250)), e.edit(f, {"op": "set_layer", "layer": "two", "index": 0}))),
    "more than 4,096 keys on a drawing's parts": (True, lambda e, f: many_keys(e, f, 1440)),
    "fewer than 4,096 keys from a file": (True, lambda e, f: many_keys(e, f, 900)),
    "many pictures, 77 MB": (True, lambda e, f: many_pictures(e, f)),
    "an effect that follows the camera of a 3D scene": (True, follows),
    "41 photographs in a 3D scene": (True, photographs),
    "a picture on one side of a box in a 3D scene": (True, on_top),
    "a version without changes of its own used as the main one": (True, lambda e, f: version(e, f, main=True, own=False)),
    # For 0.9.11.
    "a label held at a point of a 3D scene": (True, holds),
    "a group held at a point of a 3D scene": (True, lambda e, f: holds(e, f, True)),
    "a graph without its formula, point and value": (True, lambda e, f: e.edit(f, {"op": "set_plot", "group": "wave", "y": "sin(x)", "x": [0, "2*pi"], "start": 1, "draw": 3, "formula": False, "point": False, "value": False})),
    "an effect with samples 4": (True, smooth),
    "a caption with the narrow French space": (True, lambda e, f: e.edit(f, dict(CUE, text="Attends\u202f!"))),
    # For 0.10.0.
    "a scene of a film": (False, scene_of_film),
    "a part of a film made a scene": (False, lambda e, f: e.edit(f, {"op": "set_sequence", "id": "part", "name": "Part", "clips": ["one"]})),
    "a part of a 3D scene that is see-through": (False, lambda e, f: e.edit(f, {"op": "set_scene", "layer": "s", "scene": {"parts": {"back": {"shape": "box", "size": [1, 1, 0.1], "color": "#c02020"}, "pane": {"shape": "box", "size": [1, 1, 0.05], "at": [0, 0, 1], "color": "#7dd3fc", "opacity": 0.3}}}})),
    "a text that lies in a 3D scene": (False, lambda e, f: lies(e, f)),
    "everything after a point moved": (True, lambda e, f: (e.edit(f, LABEL), e.edit(f, {"op": "shift_from", "at": 0, "by": 1}))),
}
def reader_again(f):
    """What the older one says to a picture once the person has allowed the effect."""
    e = Engine(OLD, "read"); no = e.ask("effect_allow", f)[1]; why = no or e.ask("render_png", f, frame=60)[1]; e.close(); return why[:300].replace("\n", " ") or "DRAWN"


new, old = Engine(NEW, "new"), Engine(OLD, "old")
print("NEW contract", new.contract, "- OLD contract", old.contract)
for n, (opens, make) in enumerate(CASES.values()):
    for undone in (False, True) if not opens else (False,):
        f = f"case{n}{'u' if undone else ''}.toma"
        what = list(CASES)[n] + (", undone again" if undone else "")
        try:
            maker = Engine(NEW, "make")
            maker.call("project_create", f, width=640, height=360, frame_rate="30")
            m = maker.call("media_import", f, path="media/one.mp4")["hash"]
            maker.edit(f, {"op": "add_clip", "id": "one", "media": m, "stream": "video", "start": 0, "duration": 8, "sound": True})
            before = maker.call("project_status", f)["head_revision"]
            make(maker, f)
            if undone:
                maker.call("edit_undo", f, expected_revision=maker.call("project_status", f)["head_revision"], to=before)
            head = maker.call("project_status", f)["head_revision"]
            if opens or make in (on_top,):
                maker.call("render_png", f, frame=60, output=f + "-new.png", overwrite=True)
            maker.close()
        except (RuntimeError, SystemExit) as e:
            if what.startswith("LATER"):
                print("      not in this build:", what[6:], "-", str(e)[:260].replace("\n", " "))
                continue
            bad += 1
            print("WRONG", what, "- not made:", e)
            continue
        was = sums(f)
        reader = Engine(OLD, "read")
        got, why = reader.ask("project_status", f)
        drawn = look = ""
        if got:
            drawn = reader.ask("render_png", f, frame=60)[1]
            if "effect_not_allowed" in drawn:
                look = " (after the person allows it: " + (reader.ask("effect_allow", f)[1] or "yes") + ")"
            why2 = reader.ask("render_png", f, frame=60, output=f + "-old.png", overwrite=True)[1]
            look += " | drawn: " + (why2[:300].replace("\n", " ") or likeness(f"{WORK}/{f}-new.png", f"{WORK}/{f}-old.png"))
        written, wont = reader.ask("edit_apply", f, expected_revision=head, ops=[dict(LABEL, id="old", y=300)]) if not got else (None, "")
        reader.close()
        same = sums(f) == was
        clean = "newer_format" in why and "newer_format" in wont if not got else not drawn or "effect_not_allowed" in drawn
        if make in UNDRAWN:
            again = reader_again(f)
            clean = "newer" in again
            look += " | drawn after the yes: " + again
        ok = bool(got) == opens and clean and same and not written
        bad += not ok
        if got and opens:
            # The older one edits what the newer one saved, and the newer one goes on from there.
            e = Engine(OLD, "read")
            made, refused = e.ask("edit_apply", f, expected_revision=head, ops=[dict(LABEL, id="by-the-older", y=300, start=0, duration=2)])
            e.close()
            e = Engine(NEW, "make")
            there = json.dumps(e.ask("project_status", f, detail="full")[0] or "")
            e.close()
            edited = bool(made) and "by-the-older" in there
            bad += not edited
            if "64 MB" in what:
                # Past its own limit the older one brings nothing new in, a font neither, and says so. What is there can be changed.
                bad -= not edited
                e = Engine(OLD, "read")
                moved, why3 = e.ask("edit_apply", f, expected_revision=head, ops=[{"op": "set_transform", "clip": "one", "scale": 0.5}])
                e.close()
                bad += made is not None or not moved
                print("good " if made is None and moved else "WRONG", what, "- the older one changes what is there and refuses what is new:", refused[:260], why3[:200])
                edited = True
            print("good " if edited else "WRONG", what, "- the older one edits it, and the newer one sees the edit", refused[:200])
        print("good " if ok else "WRONG", what, "- the older one", "opens it" if got else "refuses it", "- the file", "is as it was" if same else "HAS CHANGED", "-", (why or drawn)[:190].replace("\n", " "), look, "| an edit:" if not got else "", wont[:150].replace("\n", " "))
new.close(), old.close()
print(bad, "failed")
sys.exit(bool(bad))
