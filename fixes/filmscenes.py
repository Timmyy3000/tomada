"""filmscenes.py <new programs> <0.9.10's programs> <work> [make <folder>]: a film of 16 scenes beside the same film flat, of dummies: a colour, a name, a moving square and a tone for each scene, and one tone through the whole film. Export, locks, the refusal by 0.9.10, and undo in one scene. `make`: only the two films, for the trial in the app."""
import colorsys, hashlib, os, shutil, sys
HERE = os.path.dirname(os.path.abspath(__file__)); ARGV = sys.argv; sys.argv = ["fixes.py", "none", *ARGV[1:4]]
SRC = open(HERE + "/fixes.py", encoding="utf8").read(); exec(SRC[:SRC.rindex("os.makedirs(WORK, exist_ok=True)")])
N, LONG = 16, 6
colour = lambda k: "#%02x%02x%02x" % tuple(round(255 * v) for v in colorsys.hsv_to_rgb(k / N, .75, .8))
hz = lambda k: 400 + 50 * k
def body(k, at=0, pre="", group=None):
    """What scene k holds: as it stands in the scene, or moved to `at` with its ids and group for the flat film."""
    g = {"group": group} if group else {}
    return [{"op": "add_vector", "id": pre + "back", "path": "M0 0H1280V720H0Z", "fill": colour(k), "start": at, "duration": LONG, **g}, {"op": "add_vector", "id": pre + "box", "path": "M0 0H60V60H0Z", "fill": "#ffffff", "x": 40, "y": 600, "start": at, "duration": LONG, **g}, {"op": "set_keyframes", "layer": pre + "box", "property": "position", "keys": [{"at": 0, "value": {"x": 40, "y": 600}}, {"at": LONG, "value": {"x": 1180, "y": 600}}]},
            {"op": "add_text", "id": pre + "name", "text": f"Scene {k + 1}", "font": "DM Sans 700", "size_px": 120, "x": 640, "y": 380, "align": "center", "color": "#ffffff", "start": at, "duration": LONG, **g}]
def make(root):
    e = Engine(NEW, root)
    for k in range(N): ff("-f", "lavfi", "-i", f"sine=f={hz(k)}:r=48000:d={LONG}", "-af", "volume=0.5", "-ac", 2, f"{root}/tone{k}.wav")
    ff("-f", "lavfi", "-i", f"sine=f=220:r=48000:d={N * LONG}", "-af", "volume=0.5", "-ac", 2, root + "/through.wav"); problems = []
    for f in ("scenes.toma", "flat.toma"):
        e.call("project_create", f, width=1280, height=720, frame_rate="24"); h = [e.call("media_import", f, path=f"tone{k}.wav")["hash"] for k in range(N)]; t = e.call("media_import", f, path="through.wav")["hash"]; ops = []
        for k in range(N):
            if f == "scenes.toma":
                got, why = e.ask("edit_apply", f, expected_revision=e.head(f), ops=[{"op": "set_sequence", "id": f"s{k + 1}", "name": f"Part {k + 1}"}]); problems += [why] if got is None else []
                got, why = e.ask("edit_apply", f, sequence=f"s{k + 1}", expected_revision=e.head(f), ops=body(k) + [{"op": "add_clip", "id": "tone", "media": h[k], "stream": "audio", "track": 0, "start": 0, "duration": LONG}]); problems += [why] if got is None else []
                ops += [{"op": "add_clip", "id": f"c{k + 1}", "media": f"sequence:s{k + 1}", "stream": "video", "track": 0, "start": k * LONG, "duration": LONG, "sound": True}]
            else: ops += body(k, k * LONG, f"p{k + 1}-", f"p{k + 1}") + [{"op": "add_clip", "id": f"p{k + 1}-tone", "media": h[k], "stream": "audio", "track": 0, "start": k * LONG, "duration": LONG}]
        got, why = e.ask("edit_apply", f, expected_revision=e.head(f), ops=ops + [{"op": "add_clip", "id": "through", "media": t, "stream": "audio", "track": 1, "start": 0, "duration": N * LONG}]); problems += [why] if got is None else []
    e.close(); return problems
def parts(root):
    """16 projects of their own, "Part 1" to "Part 16", with a tone each, one of another size, and an empty film."""
    e = Engine(NEW, root); problems = []
    for k in range(N):
        f = f"Part {k + 1}.toma"; ff("-f", "lavfi", "-i", f"sine=f={hz(k)}:r=48000:d={LONG}", "-af", "volume=0.5", "-ac", 2, f"{root}/tone{k}.wav"); e.call("project_create", f, width=1280, height=720, frame_rate="24"); h = e.call("media_import", f, path=f"tone{k}.wav")["hash"]
        got, why = e.edit(*body(k), {"op": "add_clip", "id": "tone", "media": h, "stream": "audio", "track": 0, "start": 0, "duration": LONG}, film=f); problems += [why] if got is None else []
    e.call("project_create", "Part 17 is square.toma", width=720, height=720, frame_rate="24"); e.edit({"op": "add_vector", "id": "b", "path": "M0 0H720V720H0Z", "fill": "#888888", "start": 0, "duration": 3}, film="Part 17 is square.toma"); e.call("project_create", "The film.toma", width=1280, height=720, frame_rate="24"); e.edit({"op": "add_vector", "id": "b", "path": "M0 0H9V9H0Z", "fill": "#888888", "start": 0, "duration": 1}, film="The film.toma"); e.edit({"op": "remove_layer", "id": "b"}, film="The film.toma"); e.close(); return problems
if ARGV[4:5] == ["parts"]: print(parts(ARGV[5]) or "made"); sys.exit()
if ARGV[4:5] == ["make"]: print(make(ARGV[5]) or "made"); sys.exit()
root = f"{WORK}/scenes"; p = make(root); say(not p, "the film with 16 scenes and the flat one are made", p[:2]); e = Engine(NEW, root)
for n in (0, 143, 144, 700, 1450, 2303): 
    for f in ("scenes", "flat"): e.call("render_png", f + ".toma", frame=n, output=f"{f}.png", overwrite=True)
    q = re.findall(r"average:([\d.]+|inf)", ff("-i", root + "/scenes.png", "-i", root + "/flat.png", "-lavfi", "psnr", "-f", "null", "-")[1]); say(q == ["inf"], f"frame {n}: the same to the pixel", q)
sums = {}
for f in ("scenes", "flat"):
    got, why = e.ask("render_range", f + ".toma", start=64, end=69, output=f + ".mp4", overwrite=True); say(got is not None, f"{f}: 5 s across two scenes exported", why)
    sums[f] = [hashlib.sha256(subprocess.run([NEW + "/ffmpeg.exe", "-v", "error", "-i", f"{root}/{f}.mp4", *a, "-"], capture_output=True).stdout).hexdigest()[:12] for a in (["-an", "-f", "rawvideo", "-pix_fmt", "yuv420p"], ["-vn", "-f", "s16le"])]
say(sums["scenes"][0] == sums["flat"][0], "the export's picture is that of the flat film", sums); say(sums["scenes"][1] == sums["flat"][1], "and its sound too", sums)
f = "scenes.toma"; before = {k: e.call("project_status", f)["head_revision"] for k in "a"}
got, why = e.ask("edit_apply", f, sequence="s11", expected_revision=e.head(f), ops=[{"op": "update_text", "id": "name", "text": "Changed"}]); say(got is not None, "a word changed in scene 11", why)
got, why = e.ask("edit_apply", f, sequence="s12", expected_revision=e.head(f), ops=[{"op": "update_text", "id": "name", "text": "Twelve"}]); got, why = e.ask("edit_undo", f, sequence="s11", expected_revision=e.head(f)); say(got is not None, "Undo in scene 11", why)
seen = {x["text"] for w in ("Scene", "Twelve", "Changed") for x in e.call("timeline_inspect", f, find=w).get("found", [])}; say("Scene 11" in seen and "Twelve" in seen and "Changed" not in seen, "takes back that one and leaves scene 12 alone", sorted(seen)[:20])
got, why = e.ask("edit_apply", f, expected_revision=e.head(f), ops=[{"op": "set_track", "track": 0, "stream": "video", "locked": True}]); say(got is not None, "the scenes' track is locked", why)
for what, tool, a in (("an edit", "edit_apply", {"ops": [{"op": "update_text", "id": "name", "text": "No"}]}), ("Undo", "edit_undo", {})):
    got, why = e.ask(tool, f, sequence="s12", expected_revision=e.head(f), **a); say(got is None and "lock" in why.lower(), f"{what} in a locked scene is refused, and why", why or got)
e.edit({"op": "set_track", "track": 0, "stream": "video", "locked": False}, film=f); e.close()
h = lambda: hashlib.sha256(open(f"{root}/{f}", "rb").read()).hexdigest(); was = h(); o = Engine(OLD, root)
for tool, a in (("project_status", {}), ("render_png", {"frame": 5})): got, why = o.ask(tool, f, **a); say(got is None and "newer" in why, f"0.9.10 refuses the film ({tool})", why or got)
got, why = o.ask("project_status", "flat.toma"); say(got is not None, "and opens the flat one", why); o.close(); say(h() == was, "the file is as it was", was[:12]); print(bad, "failed"); sys.exit(bool(bad))
