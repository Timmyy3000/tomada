"""eleven.py <held|lines|graph|captions|missing|films|same|draft|make> <new programs> <0.9.10's programs> <work>: what is new in 0.9.11, beside the public 0.9.10. `make`: the film for the trial in the app."""
import glob, math, os, shutil, sys
HERE = os.path.dirname(os.path.abspath(__file__))
SRC = open(HERE + "/fixes.py", encoding="utf8").read(); exec(SRC[:SRC.rindex("os.makedirs(WORK, exist_ok=True)")].replace("0.9.7", "0.9.10"))
NINE = open(HERE + "/nine.py", encoding="utf8").read(); exec(NINE[NINE.index("FLOOR_FX ="):NINE.rindex("globals()[PART]()")].replace("0.9.8", "0.9.10"))
os.makedirs("C:/out", exist_ok=True)
P = [-1.5, 1.1, 0]
raw = lambda png, fmt="rgb24": subprocess.run([NEW + "/ffmpeg.exe", "-v", "error", "-i", png, "-f", "rawvideo", "-pix_fmt", fmt, "-"], capture_output=True).stdout
def move(keys): return {"op": "set_keyframes", "layer": "things", "property": "scene", "param": "camera.eye", "keys": [{"at": t, "value": list(v)} for t, v in keys]}
def stage(e, f, *more):
    """A scene whose camera goes round, with a red ball at P, and a green square that is held there."""
    e.call("project_create", f, width=1280, height=720, frame_rate="24")
    got, why = e.edit({"op": "set_scene", "layer": "things", "scene": {"camera": {"eye": list(KEYS[0][1]), "at": [0, 0.4, 0], "fov": 40}, "parts": {"red": {"shape": "ball", "size": [.16, .16, .16], "at": P, "color": "#ff0000", "glow": 1}, "front": {"shape": "box", "size": [.5, .8, .5], "at": [1.5, 0, 0], "color": "#c8b070"}}}}, {"op": "set_layer", "layer": "things", "start": 0, "duration": 4}, move(KEYS),
        {"op": "add_vector", "id": "label", "path": "M0 0H60V60H0Z", "fill": "#00ff00", "x": 100, "y": 100, "start": 0, "duration": 4}, *more, film=f); say(got is not None, "the scene and a drawing", why)
def middle(e, f, n, name):
    e.call("render_png", f, frame=n, output=name + ".png", overwrite=True); p = f"{e.root}/{name}.png"; shutil.copy(p, f"C:/out/{name}.png"); box = patch(p, "green"); return ((box[0] + box[1] + 1) / 2, (box[2] + box[3] + 1) / 2, box[1] - box[0] + 1) if box else None
def open_it(programs, name): root = f"{WORK}/{name}"; e = Engine(programs, root); e.root = root; return e
def make(root=None, e=None):
    """For the app: the scene with the held label and one that is free, captions in the bundled font and in one that lacks things."""
    f = "held.toma"; stage(e, f, {"op": "add_text", "id": "free", "text": "Free", "font": "DM Sans 700", "size_px": 50, "x": 1100, "y": 650, "align": "center", "color": "#ffffff", "start": 0, "duration": 4}); got, why = e.edit({"op": "set_layer", "layer": "label", "follow": {"scene": "things", "at": P}}, film=f); say(got is not None, "held", why)
    shutil.copy(HERE + "/NotoSansArabic-Bold.ttf", e.root + "/arabic.ttf"); f = "words.toma"; e.call("project_create", f, width=1280, height=720, frame_rate="24"); h = e.call("asset_import", f, path="arabic.ttf", kind="font")["hash"]; back = {"op": "add_vector", "id": "back", "path": "M0 0H1280V720H0Z", "fill": "#204060", "start": 0, "duration": 12}
    got, why = e.edit(back, {"op": "set_captions", "captions": {"cues": [{"id": "one", "start": 0, "end": 3, "text": "First line"}, {"id": "two", "start": 3, "end": 6, "text": "Second line"}], "style": {"font": h, "size": 60}}}, film=f); say(got is not None, "captions in the other font", why)
    f = "chinese.toma"; e.call("project_create", f, width=1280, height=720, frame_rate="24"); h = chinese(e, f); got, why = e.edit(back, {"op": "set_captions", "captions": {"cues": [{"id": "one", "start": 0, "end": 6, "text": "短"}], "style": {"font": h, "size": 24}}}, film=f); say(got is not None, "a Chinese caption", why)
def chinese(e, f):
    """A font with these Chinese characters, cut out of one of this computer's collections: Tomada takes single fonts."""
    made = e.root + "/chinese.ttf"
    if not os.path.exists(made):
        subprocess.run([sys.executable, "-m", "pip", "install", "-q", "fonttools"], check=True, capture_output=True)
        from fontTools import subset, ttLib
        font = ttLib.TTFont("C:/Windows/Fonts/msyh.ttc", fontNumber=0); cut = subset.Subsetter(subset.Options()); cut.populate(text="漢字的字幕很長短 !abcdefghijklmnopqrstuvwxyz"); cut.subset(font); font.save(made)
    return e.call("asset_import", f, path="chinese.ttf", kind="font")["hash"]
def held():
    """A label at a point of a scene: where the camera shows the point, all through the move and after another move."""
    e = open_it(NEW, "held"); f = "film.toma"; stage(e, f); free = middle(e, f, 40, "held-free"); say(free and abs(free[0] - 130) < 1.5 and abs(free[1] - 130) < 1.5, "free, it lies where it was put", free)
    got, why = e.edit({"op": "set_layer", "layer": "label", "follow": {"scene": "things", "at": P}}, film=f); say(got is not None, "held at a point of the scene", why); sizes = {}
    for n in (0, 12, 24, 36, 48, 60, 72, 90):
        m = middle(e, f, n, f"held-{n}"); x, y = seen_at(P, n / 24); say(m and abs(m[0] - x) < 1.5 and abs(m[1] - y) < 1.5, f"frame {n}: its middle is where the camera shows the point", f"{m} for {x:.1f}, {y:.1f}"); sizes[n] = m and round(m[2])
        # The engine says the same.
        if n in (12, 60): at = json.dumps(e.call("layer_inspect", f, layer="label", frame=n).get("pose", {}).get("held")); say("at" in at, "and layer_inspect names it", at)
    dist = lambda t: math.dist(eye(t), P); a, b = min(sizes, key=lambda n: dist(n / 24)), max(sizes, key=lambda n: dist(n / 24)); say(sizes[a] > sizes[b] * 1.2, "nearer to the camera it is larger", sizes)
    other = [(0, (0, 2.2, 7)), (2, (-3, 1, 5)), (4, (0, 3, 6))]; got, why = e.edit(move(other), film=f); say(got is not None, "another camera move", why); was = list(KEYS); KEYS[:] = other
    for n in (24, 48, 84): m = middle(e, f, n, f"held-other-{n}"); x, y = seen_at(P, n / 24); say(m and abs(m[0] - x) < 1.5 and abs(m[1] - y) < 1.5, f"after it, frame {n}: still at the point", f"{m} for {x:.1f}, {y:.1f}")
    got, why = e.edit({"op": "set_layer", "layer": "label", "follow": None}, film=f); m = middle(e, f, 40, "held-letgo"); say(m and m[:2] == free[:2], "let go, it is back where it was", (why, m, free)); got, why = e.edit({"op": "set_layer", "layer": "label", "follow": {"scene": "things", "at": P}}, film=f); got, why = e.edit({"op": "remove_layer", "id": "things"}, film=f); say(got is None and "hold" in why, "the scene can't go from under it", why)
    # The film in motion: the exported frames are the single ones.
    e.call("render_range", f, output="held.mkv", overwrite=True); ok = 0
    for n in (12, 48, 90): ff("-i", f"{e.root}/held.mkv", "-vf", f"select=eq(n\\,{n})", "-frames:v", 1, f"{e.root}/x{n}.png"); box = patch(f"{e.root}/x{n}.png", "green"); x, y = seen_at(P, n / 24); ok += bool(box) and abs((box[0] + box[1] + 1) / 2 - x) < 1.5 and abs((box[2] + box[3] + 1) / 2 - y) < 1.5
    KEYS[:] = was; say(ok == 3, "and in the export", ok); e.close()
RING = '''/* tomada effect
{ "name": "NAME", "version": "1.0.0", "description": "A thin ring.", "use_when": "A trial.", "fails_when": "Never.", "kind": "generator", "inputs": []MORE }
*/
fn effect(uv: vec2f) -> vec4f { let d = abs(distance(uv * size, size * 0.5) - 200.0); return select(vec4f(0.0), vec4f(1.0), d < 0.8); }
'''
def lines():
    """Thin lines of an effect: jagged without samples, smooth with four; 0.9.10 opens the film and can't draw it."""
    e = open_it(NEW, "lines"); levels = {}
    for name, more in (("rough", ""), ("smooth", ', "samples": 4')):
        f = name + ".toma"; e.call("project_create", f, width=1280, height=720, frame_rate="24"); got, why = e.ask("effect_create", f, source=RING.replace("NAME", name).replace("MORE", more)); say(got is not None, f"the effect, {name}", why); got, why = e.edit({"op": "add_vector", "id": "r", "effect": name, "start": 0, "duration": 2}, film=f); say(got is not None, "on the film", why)
        e.call("render_png", f, frame=10, output=name + ".png", overwrite=True); shutil.copy(f"{e.root}/{name}.png", "C:/out"); r = raw(f"{e.root}/{name}.png", "gray"); levels[name] = len(set(r)), sum(1 for v in r if 8 < v < 247)
    say(levels["rough"][1] == 0, "without it, a pixel is on the line or not", levels); say(levels["smooth"][0] >= 4 and levels["smooth"][1] > 500, "with it, the edge has steps between", levels); e.close()
    o = open_it(OLD, "lines"); got, why = o.ask("project_status", "smooth.toma"); say(got is not None, "0.9.10 opens the film", why); got, why = o.ask("render_png", "smooth.toma", frame=10, output="old.png", overwrite=True); say(got is None and "newer" in why, "and doesn't draw it, saying a newer one is needed", why or got); got, why = o.edit({"op": "add_vector", "id": "x", "path": "M0 0H9V9H0Z", "fill": "#ffffff"}, film="smooth.toma"); say(got is not None, "it can edit it", why); o.close()
def graph():
    e = open_it(NEW, "graph"); f = "film.toma"; e.call("project_create", f, width=1280, height=720, frame_rate="24"); ids = lambda: {l["id"] for l in e.call("project_status", f, detail="full")["state"]["layers"]}
    got, why = e.edit({"op": "set_plot", "group": "wave", "y": "sin(x)", "x": [0, "2*pi"], "start": 0, "draw": 1, "duration": 5}, film=f); say(got is not None, "a graph", why); full = ids(); got, why = e.edit({"op": "set_plot", "group": "wave", "formula": False, "point": False, "value": False}, film=f); less = ids(); say(got is not None and less < full, "without its formula, point and value", why or sorted(full - less)); e.call("render_png", f, frame=60, output="less.png", overwrite=True); shutil.copy(e.root + "/less.png", "C:/out/graph-less.png"); e.close()
    o = open_it(OLD, "graph"); got, why = o.ask("render_png", f, frame=60, output="old.png", overwrite=True); say(got is not None and raw(o.root + "/old.png") == raw(o.root + "/less.png"), "0.9.10 opens it and draws the same", why); o.close()
    e = open_it(NEW, "graph"); got, why = e.edit({"op": "set_plot", "group": "wave", "formula": True, "point": True, "value": True}, film=f); say(got is not None and ids() == full, "and with all of it again", why or sorted(ids() ^ full)); e.close()
def captions():
    """The three kinds of caption that stopped a film in 0.9.10."""
    for who, programs in (("0.9.10", OLD), ("new", NEW)):
        e = open_it(programs, "captions-" + who); shutil.copy(HERE + "/NotoSansArabic-Bold.ttf", e.root + "/arabic.ttf")
        for kind, text, taken, seen in (("the narrow space before !", "Attends\u202f!", True, True), ("a letter with an accent no one font has", "\u0628\u0301", False, None), ("600 Chinese characters in a row", "漢字的字幕很長" * 86, True, True), ("e and its accent apart", "e\u0301te\u0301", True, True)):
            f = f"c{abs(hash(kind)) % 9999}.toma"; e.call("project_create", f, width=1280, height=720, frame_rate="24"); h = chinese(e, f) if "Chinese" in kind else e.call("asset_import", f, path="arabic.ttf", kind="font")["hash"]
            got, why = e.edit({"op": "add_vector", "id": "back", "path": "M0 0H1280V720H0Z", "fill": "#204060", "start": 0, "duration": 4}, {"op": "set_captions", "captions": {"cues": [{"id": "q", "start": 0, "end": 4, "text": text}], "style": {"font": h, "size": 24 if "Chinese" in kind else 60}}}, film=f); drew = why2 = None
            if got: drew, why2 = e.ask("render_png", f, frame=12, output="c.png", overwrite=True)
            ink = sum(1 for v in raw(e.root + "/c.png", "gray") if v > 200) if drew else 0
            if drew: shutil.copy(e.root + "/c.png", f"C:/out/captions-{who}-{kind[:12].replace(' ', '-')}.png")
            if who == "0.9.10": print("      0.9.10,", kind + ":", "taken," if got else "refused,", "drawn" if drew else "NOT DRAWN: SHOWS THE FAULT" if got else "", (why or why2 or "")[:200])
            elif taken: say(got is not None and drew is not None and ink > 100, f"{kind}: taken and drawn", why or why2 or ink)
            else: say(got is None and "U+0301" in why, f"{kind}: refused as it is written, and named", why)
        e.close()
def missing():
    e = open_it(NEW, "missing"); f = "film.toma"; e.call("project_create", f, width=1280, height=720, frame_rate="24"); text = lambda i, t: {"op": "add_text", "id": i, "text": t, "font": "DM Sans 700", "size_px": 40, "x": 20, "y": 100}
    got, why = e.edit(text("a", "日本 and"), {"op": "add_cue", "start": 0, "end": 1, "text": "語"}, {"op": "set_scene", "layer": "s", "scene": {"parts": {"w": {"word": "五", "font": "DM Sans 700"}}}}, film=f); say(got is None and all(f"U+{ord(c):04X}" in why for c in "日本語五"), "all of a text, a caption and a 3D word named at once", why); got, why = e.edit({"op": "set_scene", "layer": "s", "scene": {"parts": {"w": {"word": "五", "font": "DM Sans 700"}}}}, film=f); say(got is None and "U+4E94" in why, "a 3D word with a letter its font lacks is refused", why); e.close()
def films():
    """Films made with 0.9.10, opened and compared: captions, a graph, a 3D scene with a word and a page on a box, an effect of its own, an effect with the camera, a group."""
    old = open_it(OLD, "films"); f = "film.toma"; old.call("project_create", f, width=1280, height=720, frame_rate="24"); ff("-f", "lavfi", "-i", "testsrc2=s=400x400", "-frames:v", 1, old.root + "/page.png"); page = old.call("asset_import", f, path="page.png", kind="image")["hash"]
    for fx in (FLOOR_FX, RAIN_FX): old.call("effect_create", f, source=fx)
    parts = [("the scene", [{"op": "set_scene", "layer": "things", "scene": {"camera": {"eye": list(KEYS[0][1]), "at": [0, .4, 0], "fov": 40}, "parts": {"w": {"word": "Penny", "font": "DM Sans 700", "at": [0, .8, 0], "color": "#c03020"}, "t": {"shape": "box", "size": [1.6, .2, 1.6], "side": "top", "picture": page}}}}, {"op": "set_layer", "layer": "things", "start": 0, "duration": 4}, move(KEYS)]),
        ("effects with its camera", [{"op": "add_vector", "id": "rain", "effect": "rain_round", "follow": "things", "start": 0, "duration": 4}, {"op": "add_vector", "id": "burst", "effect": "sparks", "start": 1, "duration": 2}]), ("a graph", [{"op": "set_plot", "group": "wave", "y": "sin(x)", "x": [0, "2*pi"], "start": 0, "draw": 2, "duration": 4}]),
        ("captions", [{"op": "set_captions", "captions": {"cues": [{"id": "a", "start": 0, "end": 2, "text": "Ça, c’est l’été: a caption that is long enough to go over two lines of the film"}, {"id": "b", "start": 2, "end": 4, "text": "Привет, second"}], "style": {"size": 48, "look": "box"}}}]), ("a text of two lines in a group", [{"op": "add_text", "id": "t", "text": "Two\nlines", "font": "DM Sans 700", "size_px": 60, "x": 200, "y": 200, "color": "#ffffff", "start": 0, "duration": 4, "group": "g"}, {"op": "add_effect", "group": "g", "effect": "blur", "radius": 3, "id": "b"}])]
    for what, ops in parts: got, why = old.edit(*ops, film=f); say(got is not None, f"0.9.10 makes {what}", why)
    marks = (6, 30, 52, 80); [old.call("render_png", f, frame=n, output=f"o{n}.png", overwrite=True) for n in marks]; full = json.dumps(old.call("project_status", f, detail="full")["state"], sort_keys=True); old.close(); new = open_it(NEW, "films")
    say(json.dumps(new.call("project_status", f, detail="full")["state"], sort_keys=True) == full, "the new one reads the same film", ""); [new.ask("effect_allow", f)]
    for n in marks:
        got, why = new.ask("render_png", f, frame=n, output=f"n{n}.png", overwrite=True); a, b = raw(f"{new.root}/o{n}.png"), raw(f"{new.root}/n{n}.png") if got else b""; worst = max((abs(p - q) for p, q in zip(a, b) if p != q), default=0); say(len(a) == len(b) and worst <= 1, f"frame {n}: the same picture", why or f"largest difference {worst}")
    shutil.copy(f"{new.root}/n52.png", "C:/out/films-52.png"); new.close()
if PART == "make": e = Engine(NEW, WORK); e.root = WORK; make(e=e); e.close()
else: globals()[PART]()
print(bad, "failed"); sys.exit(bool(bad))
