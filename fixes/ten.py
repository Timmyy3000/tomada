"""ten.py <words|side|end|same|draft> <new programs> <0.9.9's programs> <work>: what is new in 0.9.10, beside the public 0.9.9."""
import os, shutil, sys
HERE = os.path.dirname(os.path.abspath(__file__))
SRC = open(HERE + "/fixes.py", encoding="utf8").read(); exec(SRC[:SRC.rindex("os.makedirs(WORK, exist_ok=True)")].replace("0.9.7", "0.9.9"))
NINE = open(HERE + "/nine.py", encoding="utf8").read(); exec(NINE[NINE.index("def same():"):NINE.rindex("globals()[PART]()")].replace("0.9.8", "0.9.9"))
os.makedirs("C:/out", exist_ok=True)


def words():
    """Where a line is, without reading the film."""
    root = f"{WORK}/words"; e = Engine(NEW, root); f = "film.toma"; e.call("project_create", f, width=640, height=360, frame_rate="30")
    ops = [{"op": "add_text", "id": f"t{i}", "text": f"line number {i}", "font": "DM Sans 700", "size_px": 30, "x": 20, "y": 100, "color": "#ffffff", "start": i, "duration": 1} for i in range(200)]
    ops += [{"op": "update_text", "id": "t150", "text": "Every\nPenny counts"}, {"op": "set_captions", "captions": {"cues": [{"id": "c1", "start": 5, "end": 6, "text": "we saved every"}, {"id": "c2", "start": 6, "end": 7, "text": "penny we had"}]}}, {"op": "set_scene", "layer": "s", "scene": {"parts": {"sign": {"word": "Every penny", "font": "DM Sans 700"}}}}, {"op": "set_layer", "layer": "s", "start": 20, "duration": 5}]
    got, why = e.edit(*ops); say(got is not None, "a film with 200 titles, captions and a 3D word", why)
    got, why = e.ask("timeline_inspect", f, find="every penny"); found = (got or {}).get("found", []); say(len(found) == 3 and {x["kind"] for x in found} == {"text", "caption", "word"}, "found in a title of two lines, across two captions and in a 3D scene", why or found)
    say(next((x for x in found if x["kind"] == "text"), {}).get("id") == "t150", "with the layer it is in", ""); size = len(json.dumps(got or {})); whole = len(json.dumps(e.call("project_status", f, detail="full"))); say(size < whole / 20, "with far less to read than the film", f"{size} of {whole} bytes")
    got, why = e.ask("timeline_inspect", f, find="nowhere at all"); say(got is not None and not got.get("found"), "and what isn't there isn't found", why or got); e.close()


def side():
    """A picture on the top of a box only."""
    root = f"{WORK}/side"; e = Engine(NEW, root); f = "film.toma"; e.call("project_create", f, width=640, height=360, frame_rate="24"); ff("-f", "lavfi", "-i", "color=red:s=400x400", "-frames:v", "1", root + "/red.png"); h = e.call("asset_import", f, path="red.png", kind="image")["hash"]
    share = {}
    for name in ("top", "front"):
        got, why = e.edit({"op": "set_scene", "layer": "s", "scene": {"camera": {"eye": [0, 6, 0.01] if name == "top" else [0, 0.5, 6], "at": [0, 0.5, 0], "fov": 30}, "parts": {"box": {"shape": "box", "size": [1, 1, 1], "round": 0, "color": "#2040ff", "picture": h, "side": "top"}}}}, {"op": "set_layer", "layer": "s", "start": 0, "duration": 2 if name == "top" else 3}); say(got is not None, f"a picture on the top, seen from the {name}", why)
        e.call("render_png", f, frame=5, output=name + ".png", overwrite=True); shutil.copy(f"{root}/{name}.png", f"C:/out/side-{name}.png"); raw = subprocess.run([NEW + "/ffmpeg.exe", "-v", "error", "-i", f"{root}/{name}.png", "-f", "rawvideo", "-pix_fmt", "rgba", "-"], capture_output=True).stdout; px = [raw[i:i + 4] for i in range(0, len(raw), 4) if raw[i + 3] > 200]
        # Of what has a colour: round the box it is black.
        red, blue = sum(p[0] > p[2] + 40 for p in px), sum(p[2] > p[0] + 40 for p in px); share[name] = (red / max(red + blue, 1), blue / max(red + blue, 1), red + blue); say(red + blue > 5000, f"the box is there, seen from the {name}", red + blue)
    say(share["top"][0] > .9, "from above it is the picture", share); say(share["front"][1] > .9, "from the front it has the part's own colour", share); e.close()


def end():
    """A sound a few samples longer than the picture: one frame too many in 0.9.9, none in the new one."""
    count = {}
    for who, programs in (("0.9.9", OLD), ("new", NEW)):
        root = f"{WORK}/end-{who}"; e = Engine(programs, root); f = "film.toma"; e.call("project_create", f, width=320, height=180, frame_rate="24"); ff("-f", "lavfi", "-i", "testsrc2=size=320x180:rate=24", "-t", 4, "-c:v", "libx264", "-pix_fmt", "yuv420p", root + "/v.mp4"); ff("-f", "lavfi", "-i", "sine=r=48000", "-t", 5, root + "/a.wav")
        v, a = (e.call("media_import", f, path=p)["hash"] for p in ("v.mp4", "a.wav")); got, why = e.edit({"op": "add_clip", "id": "v", "media": v, "stream": "video", "track": 0, "start": 0, "duration": 3}, {"op": "add_clip", "id": "a", "media": a, "stream": "audio", "track": 0, "start": 0, "duration": "144050/48000"}); say(got is not None, f"{who}: made", why)
        got, why = e.ask("render_range", f, output="out.mp4", overwrite=True); say(got is not None, f"{who}: exported", why); said = ff("-i", root + "/out.mp4", "-map", "0:v:0", "-c", "copy", "-f", "null", "-")[1]; count[who] = int(re.findall(r"frame=\s*(\d+)", said)[-1]); e.close()
    print("      0.9.9 has", count["0.9.9"], "frames for 3 s at 24", "SHOWS THE FAULT" if count["0.9.9"] == 73 else ""); say(count["new"] == 72, "the new one ends with the picture", count)


globals()[PART](); print(bad, "failed"); sys.exit(bool(bad))
