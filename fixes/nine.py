"""nine.py <follow|pictures|journal|same|draft> <new programs> <0.9.8's programs> <work>: what is new in 0.9.9, beside the public 0.9.8."""
import math, os, shutil, sqlite3, sys
SRC = open(os.path.dirname(os.path.abspath(__file__)) + "/fixes.py", encoding="utf8").read()
exec(SRC[:SRC.rindex("os.makedirs(WORK, exist_ok=True)")].replace("0.9.7", "0.9.8"))
os.makedirs("C:/out", exist_ok=True)
FLOOR_FX = """/* tomada effect
{ "name": "grid_floor", "version": "1.0.0", "description": "A floor of squares that goes on for ever, one of them green.", "use_when": "Below a 3D scene.", "fails_when": "Alone.", "kind": "generator", "inputs": ["camera"] }
*/
fn effect(uv: vec2f) -> vec4f {
    let way = ray(uv);
    if (way.y > -0.001) { return vec4f(0.1, 0.1, 0.3, 1.0); }
    let there = camera.eye - way * camera.eye.y / way.y;
    let cell = floor(there.xz);
    if (cell.x == 1.0 && cell.y == 0.0) { return vec4f(0.0, 0.8, 0.0, 1.0); }
    return vec4f(vec3f(0.25 + 0.1 * abs((cell.x + cell.y) % 2.0)), 1.0);
}
"""
RAIN_FX = """/* tomada effect
{ "name": "rain_round", "version": "1.0.0", "description": "Drops round the things of a scene.", "use_when": "Over a 3D scene.", "fails_when": "Alone.", "kind": "generator", "inputs": ["camera", "time"] }
*/
fn effect(uv: vec2f) -> vec4f {
    var light = 0.0;
    for (var i = 0; i < 40; i = i + 1) {
        let n = f32(i); let place = vec3f(fract(n * 0.618) * 6.0 - 3.0, 3.0 - fract(n * 0.37 + time * 0.8) * 3.0, fract(n * 0.754) * 6.0 - 3.0);
        let at = seen(place); if (at.z > 0.1) { light = max(light, 1.0 - smoothstep(0.0, 0.02 / at.z, distance(uv, at.xy))); }
    }
    return vec4f(vec3f(0.7, 0.8, 1.0) * light, light);
}
"""
KEYS = [(0, (0, 2.2, 7)), (2, (3.5, 1.6, 4.5)), (4, (-1.5, 4, 5))]


def eye(t):
    for (a, p), (b, q) in zip(KEYS, KEYS[1:]):
        if t <= b: return [x + (y - x) * (t - a) / (b - a) for x, y in zip(p, q)]


def seen_at(place, t):
    """Where the pinhole camera shows a place, in pixels of 1280 x 720."""
    e, at = eye(t), (0, 0.4, 0); sub = lambda a, b: [x - y for x, y in zip(a, b)]; dot = lambda a, b: sum(x * y for x, y in zip(a, b)); unit = lambda a: [x / math.sqrt(dot(a, a)) for x in a]; cross = lambda a, b: [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
    f = unit(sub(at, e)); r = unit(cross(f, (0, 1, 0))); u = cross(r, f); d = sub(place, e); k = 360 / math.tan(math.radians(20)) / dot(d, f)
    return 640 + dot(d, r) * k, 360 - dot(d, u) * k


def patch(png, which):
    """The middle of the corners of the green or the red square: of where it lies in the picture, as its four sides show it."""
    raw = subprocess.run([NEW + "/ffmpeg.exe", "-v", "error", "-i", png, "-f", "rawvideo", "-pix_fmt", "rgb24", "-"], capture_output=True).stdout
    on = lambda r, g, b: g > 1.6 * max(r, b, 30) if which == "green" else r > 1.8 * max(g, b, 30)
    x = [(i % 1280, i // 1280) for i in range(1280 * 720) if on(*raw[3 * i:3 * i + 3])]
    return (min(p[0] for p in x), max(p[0] for p in x), min(p[1] for p in x), max(p[1] for p in x)) if len(x) > 50 else None


def follow():
    """An effect that follows the camera: its floor stays under the things all through the move, in the picture and in the export."""
    root = f"{WORK}/follow"; e = Engine(NEW, root); f = "film.toma"
    e.call("project_create", f, width=1280, height=720, frame_rate="24")
    for fx in (FLOOR_FX, RAIN_FX): e.call("effect_create", f, source=fx)
    thing = lambda x, z, c: {"shape": "box", "size": [0.5, 0.8, 0.5], "at": [x, 0, z], "color": c}
    scene = {"camera": {"eye": list(KEYS[0][1]), "at": [0, 0.4, 0], "fov": 40}, "ground": {"kind": "none"}, "parts": {"red": {"shape": "box", "size": [1, 0.004, 1], "round": 0, "at": [2.5, 0, 0.5], "color": "#ff0000", "glow": 1}, "a": thing(-1.5, 0, "#c8b070"), "b": thing(-0.3, -1.2, "#7090c0")}}
    got, why = e.edit({"op": "set_scene", "layer": "things", "scene": scene}, {"op": "set_layer", "layer": "things", "start": 0, "duration": 4}, {"op": "set_keyframes", "layer": "things", "property": "scene", "param": "camera.eye", "keys": [{"at": t, "value": list(v)} for t, v in KEYS]},
                      {"op": "add_vector", "id": "floor", "effect": "grid_floor", "follow": "things", "index": 0, "start": 0, "duration": 4}, {"op": "add_vector", "id": "rain", "effect": "rain_round", "follow": "things", "start": 0, "duration": 4})
    if got is None: return say(False, "a floor and rain that follow a scene", why)
    say(True, "a floor and rain follow a scene", got.get("notes"))
    e.edit({"op": "set_layer", "layer": "rain", "hidden": True}); worst = {"green": 0, "red": 0}; frames = [0, 10, 24, 37, 48, 60, 73, 85, 95]
    box = lambda x0, x1, t: (lambda p: (min(a for a, _ in p), max(a for a, _ in p), min(b for _, b in p), max(b for _, b in p)))([seen_at((x, 0, z), t) for x in (x0, x1) for z in (0, 1)])
    for n in frames:
        e.call("render_png", f, frame=n, output=f"f{n}.png", overwrite=True); shutil.copy(f"{root}/f{n}.png", f"C:/out/follow-{n}.png")
        for which, x0 in (("green", 1), ("red", 2)):
            is_, should = patch(f"{root}/f{n}.png", which), box(x0, x0 + 1, n / 24); inside = should[0] > 2 and should[1] < 1277 and should[2] > 2 and should[3] < 717
            if inside: worst[which] = max(worst[which], max(abs(a - b) for a, b in zip(is_, should)) if is_ else 999)
    say(worst["green"] < 3, "the effect's square lies where the scene's camera has it, in every frame", f"off by {worst['green']:.1f} pixels at most"); say(worst["red"] < 3.5, "and so does the scene's own square beside it", f"{worst['red']:.1f}")
    got, why = e.ask("render_range", f, output="film.mp4", start=0, end=4, overwrite=True); say(got is not None, "it can be exported", why)
    for n in (24, 60, 85):
        ff("-i", root + "/film.mp4", "-vf", f"select=eq(n\\,{n})", "-frames:v", "1", f"{root}/x{n}.png"); p = float((re.findall(r"average:([\d.]+)", ff("-i", f"{root}/x{n}.png", "-i", f"{root}/f{n}.png", "-lavfi", "psnr", "-f", "null", "-")[1]) or ["99"])[0]); say(p > 34, f"frame {n} of the export is the picture at rest", f"{p:.1f} dB")
    before = patch(f"{root}/f60.png", "green"); e.edit({"op": "set_layer", "layer": "things", "hidden": True}); e.call("render_png", f, frame=60, output="h.png", overwrite=True); say(patch(root + "/h.png", "green") == before and patch(root + "/h.png", "red") is None, "with the scene hidden the effect goes on as before", before); e.edit({"op": "set_layer", "layer": "things", "hidden": False}, {"op": "set_layer", "layer": "rain", "hidden": False})
    got, why = e.edit({"op": "remove_layer", "id": "things"}); say(got is None and ("floor" in why or "rain" in why), "removing the scene alone is refused, and the effect is named", why)
    got, why = e.edit(*[{"op": "remove_layer", "id": i} for i in ("floor", "rain", "things")]); say(got is not None, "all in one edit can be removed", why)
    got, why = e.ask("edit_undo", f, expected_revision=e.head(f)); e.call("render_png", f, frame=60, output="u.png", overwrite=True); say(got is not None and patch(root + "/u.png", "green") is not None and patch(root + "/u.png", "red") is not None, "and one Undo brings all back", why); shutil.copy(root + "/u.png", "C:/out/follow-rain.png"); e.close()


def pictures():
    """41 photographs on one wall: 0.9.8 has no room for them."""
    for who, programs in (("0.9.8", OLD), ("new", NEW)):
        root = f"{WORK}/pictures-{who}"; e = Engine(programs, root); f = "film.toma"; e.call("project_create", f, width=1280, height=720, frame_rate="24"); parts = {}
        for i in range(41):
            ff("-f", "lavfi", "-i", f"testsrc2=size=1800x1200:rate=1,hue=h={i * 8}", "-frames:v", "1", f"{root}/p{i}.png"); h = e.call("asset_import", f, path=f"p{i}.png", kind="image")["hash"]
            parts[f"p{i:02d}"] = {"shape": "box", "size": [0.9, 0.6, 0.02], "round": 0, "at": [(i % 9 - 4), (i // 9) * 0.7, 0], "color": "#ffffff", "glow": 1, "picture": h}
        got, why = e.edit({"op": "set_scene", "layer": "wall", "scene": {"camera": {"eye": [0, 1.6, 11], "at": [0, 1.6, 0], "fov": 40}, "parts": parts}}, {"op": "set_layer", "layer": "wall", "start": 0, "duration": 4})
        if who == "0.9.8": say(got is None, "0.9.8 has no room for 41 photographs", why or "IT HAS"); e.close(); continue
        say(got is not None, "41 photographs in one scene", why)
        if got: say(True, "what the scene uses", (e.ask("layer_inspect", f, layer="wall")[0] or {}).get("scene_use")); e.call("render_png", f, frame=0, output="wall.png", overwrite=True); shutil.copy(root + "/wall.png", "C:/out/wall.png")
        got, why = e.edit({"op": "set_keyframes", "layer": "wall", "property": "scene", "param": "camera.eye", "keys": [{"at": 0, "value": [0, 1.6, 11]}, {"at": 2, "value": [0, 1.4, 0.9]}]}, {"op": "set_keyframes", "layer": "wall", "property": "scene", "param": "camera.at", "keys": [{"at": 0, "value": [0, 1.6, 0]}, {"at": 2, "value": [0, 1.4, 0]}]})
        say(got is not None, "the camera flies close to one of them", why); e.call("render_png", f, frame=60, output="near.png", overwrite=True); shutil.copy(root + "/near.png", "C:/out/near.png"); e.close()


def crashed(root, film):
    """A save of `film` that was cut off: half of it is on the disk, and its journal lies beside it."""
    c = sqlite3.connect(f"{root}/{film}", isolation_level=None); c.execute("PRAGMA cache_size=1"); c.execute("BEGIN IMMEDIATE"); c.execute("CREATE TABLE cut_off(x)"); c.executemany("INSERT INTO cut_off VALUES (?)", [("y" * 3000,) for _ in range(60)])
    data, left = open(f"{root}/{film}", "rb").read(), open(f"{root}/{film}-journal", "rb").read(); c.execute("ROLLBACK"); c.close(); return data, left


def journal():
    """What a crash leaves behind: it mends the film it belongs to, and does nothing to another one put in its place."""
    for who, programs in (("0.9.8", OLD), ("new", NEW)):
        root = f"{WORK}/journal-{who}"; e = Engine(programs, root)
        for f, n in (("a.toma", 12), ("b.toma", 30)):
            e.call("project_create", f, width=640, height=360, frame_rate="30")
            for i in range(n): e.edit({"op": "add_text", "id": f"t{i}", "text": f"{f} {i} " + "word " * 60, "font": "DM Sans 700", "size_px": 20, "x": 10, "y": 100, "color": "#ffffff"}, film=f)
        state = {f: e.call("project_status", f)["state_hash"] if "state_hash" in e.call("project_status", f) else e.call("project_status", f, detail="full")["state_hash"] for f in ("a.toma", "b.toma")}; e.close(); half, left = crashed(root, "a.toma")
        for name, film, whose in (("own", half, "a.toma"), ("other", open(f"{root}/b.toma", "rb").read(), "b.toma")):
            d = f"{root}/{name}"; os.makedirs(d); open(f"{d}/film.toma", "wb").write(film); open(f"{d}/film.toma-journal", "wb").write(left); e = Engine(programs, d); got, why = e.ask("project_status", "film.toma", detail="full"); e.close(); good = bool(got) and got["state_hash"] == state[whose]; files = sorted(os.listdir(d)); more = f"{why[:200] if why else ''} {files}"
            if name == "own": say(good, f"{who}: the film that crashed is mended", more)
            elif who == "0.9.8": print("      0.9.8", "KEEPS the other film" if good else "SHOWS THE FAULT: the other film is damaged or gone", more)
            else: say(good, "new: another film put in its place stays as it is", more)


def same():
    """Films of 0.9.8, opened in the new one: the same pixels, a scene with shadows too."""
    root = f"{WORK}/same"; old = Engine(OLD, root); ff("-f", "lavfi", "-i", "testsrc2=size=640x360:rate=30", "-t", 4, "-c:v", "libx264", "-pix_fmt", "yuv420p", root + "/shot.mp4")
    word = {"op": "add_text", "id": "t", "text": "Two\nlines", "font": "DM Sans 700", "size_px": 90, "x": 960, "y": 300, "align": "center", "color": "#ffffff", "start": 0, "duration": 1}
    made = {"scene": [*FLOOR, {"op": "set_layer", "layer": "s", "start": 0, "duration": 1}], "words": [word, {"op": "set_keyframes", "layer": "t", "property": "color", "keys": [{"at": 0, "value": "#ffffff"}, {"at": 1, "value": "#ff8800"}]}], "video": None}
    for name, ops in made.items():
        f = name + ".toma"; old.call("project_create", f, width=1920, height=1080, frame_rate="24")
        if ops is None: m = old.call("media_import", f, path="shot.mp4")["hash"]; ops = [{"op": "add_clip", "id": "v", "media": m, "stream": "video", "track": 0, "start": 0, "duration": 3}, {"op": "set_transform", "clip": "v", "scale": 0.7}]
        got, why = old.edit(*ops, film=f); say(got is not None, f"{name}: made in 0.9.8", why); old.call("render_png", f, frame=12, output=f"{name}-old.png", overwrite=True)
    old.close(); new = Engine(NEW, root)
    for name in made:
        got, why = new.ask("render_png", name + ".toma", frame=12, output=f"{name}-new.png", overwrite=True); p = (re.findall(r"average:([\d.]+|inf)", ff("-i", f"{root}/{name}-old.png", "-i", f"{root}/{name}-new.png", "-lavfi", "psnr", "-f", "null", "-")[1]) or [why])[0]; say(p == "inf", f"{name}: the same pixels in the new one", p)
    new.close()


globals()[PART](); print(bad, "failed"); sys.exit(bool(bad))
