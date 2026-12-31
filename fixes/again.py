"""again.py <programs> make <folder> | look <folder> <film> <out> | same <out> <out>: the stand-ins for scenes brought in, made and taken apart, what a film shows and plays, and whether two of those are alike."""
import glob, json, os, sys, wave
A = sys.argv[1]; sys.argv = ["filmscenes.py", A, A, os.environ.get("TEMP", "."), *sys.argv[2:]]; ARGV = list(sys.argv)
HERE = os.path.dirname(os.path.abspath(__file__)); s = open(HERE + "/filmscenes.py", encoding="utf8").read(); __file__ = HERE + "/filmscenes.py"; exec(s[:s.index('if ARGV[4:5] == ["parts"]')])
WASH = '''/* tomada effect
{ "name": "wash_there", "version": "1.0.0", "description": "Mixes the picture towards one colour.", "use_when": "A trial.", "fails_when": "Never.", "kind": "filter", "inputs": ["picture"],
  "params": [{ "name": "amount", "type": "number", "label": "Amount", "unit": "fraction", "min": 0, "max": 1, "default": 0.1 }] }
*/
fn effect(uv: vec2f) -> vec4f { let c = sample(uv); return vec4f(mix(c.rgb, vec3f(0.0, 0.0, 0.0), params.amount), c.a); }
'''
TIMES = [6, 30, 66, 71, 72, 73, 100, 143, 144, 145, 170, 200, 208, 215]
def ok(e, film, *ops, **k):
    got, why = e.ask("edit_apply", film, expected_revision=e.head(film), ops=list(ops), **k)
    if got is None: raise SystemExit(f"{film}: {why[:900]}")
    return got
def made(root):
    parts(root); e = Engine(NEW, root)
    ok(e, "Part 2.toma", {"op": "set_target_duration", "duration": 4}); ok(e, "Part 5.toma", {"op": "set_target_duration", "duration": "143/24"}); ok(e, "Part 9.toma", {"op": "set_target_duration", "duration": 6})
    e.call("effect_create", "Part 7.toma", source=WASH); ok(e, "Part 7.toma", {"op": "add_effect", "layer": "back", "effect": "wash_there", "id": "w"})
    os.remove(root + "/The film.toma"); e.call("project_create", "The film.toma", width=1920, height=1080, frame_rate="30")
    for i, src in enumerate(("testsrc2", "smptebars", "mandelbrot")): ff("-f", "lavfi", "-i", f"{src}=s=1280x720:r=24", "-f", "lavfi", "-i", f"sine=f={300 + 200 * i}:r=48000", "-t", 4, "-af", "volume=0.3", "-ac", 2, "-c:v", "libx264", "-preset", "veryfast", "-crf", 16, "-pix_fmt", "yuv420p", "-c:a", "aac", f"{root}/shot{i + 1}.mp4")
    f = "cut.toma"; e.call("project_create", f, width=1280, height=720, frame_rate="24"); h = [e.call("media_import", f, path=f"shot{i}.mp4")["hash"] for i in (1, 2, 3)]
    clip = lambda i, at, d: {"op": "add_clip", "id": f"k{i}", "media": h[i - 1], "stream": "video", "track": 0, "start": at, "duration": d, "source_in": "1/2", "sound": True}
    text = lambda id, words, x, y, at, d, **k: {"op": "add_text", "id": id, "text": words, "font": "DM Sans 700", "size_px": 70, "x": x, "y": y, "align": "center", "color": "#ffffff", "start": at, "duration": d, **k}
    ok(e, f, clip(1, 0, 3), clip(2, 3, 3), clip(3, 6, 3), *({"op": "add_clip", "id": f"m{t}", "media": h[m], "stream": "video", "track": t, "start": 4, "duration": 1, "source_in": 1} for t, m in ((1, 0), (2, 2))), {"op": "add_vector", "id": "bar", "path": "M0 0H900V110H0Z", "fill": "#103060", "x": 190, "y": 60, "start": 7, "duration": 2, "group": "Title"}, text("words", "One title", 640, 140, 7, 2, group="Title"), text("alone", "Alone", 640, 500, 1, 1))
    ok(e, f, {"op": "set_captions", "captions": {"cues": [{"id": "q1", "start": "1/2", "end": "2", "text": "Said in the first."}, {"id": "q2", "start": "7/2", "end": "5", "text": "Said in the second."}, {"id": "q3", "start": "29/4", "end": "17/2", "text": "Said with the title.", "group": "Title"}], "style": {"size": 48, "position": "bottom"}}})
    e.close(); print("made")
def look(root, film, out):
    os.makedirs(out, exist_ok=True); e = Engine(NEW, root); sub = "looks"; os.makedirs(f"{root}/{sub}", exist_ok=True)
    for n in TIMES: e.call("render_png", film, frame=n, output=f"{sub}/f{n}.png", overwrite=True); os.replace(f"{root}/{sub}/f{n}.png", f"{out}/f{n}.png")
    e.call("render_audio", film, output=f"{sub}/s.wav", overwrite=True); os.replace(f"{root}/{sub}/s.wav", f"{out}/s.wav"); e.close(); print("looked")
def raw(p, *a): return subprocess.run([NEW + "/ffmpeg.exe", "-v", "error", "-i", p, *a, "-"], capture_output=True).stdout
def same(a, b):
    worst, off, where = 0, 0, []
    for n in TIMES:
        x, y = (raw(f"{d}/f{n}.png", "-f", "rawvideo", "-pix_fmt", "rgb24") for d in (a, b))
        if x == y: continue
        if len(x) != len(y): worst, where = 255, where + [f"{n}: another size"]; continue
        d = [abs(p - q) for p, q in zip(x, y) if p != q]; worst = max(worst, max(d)); off += sum(v > 1 for v in d); where.append(f"{n}: {len(d)} values, at most {max(d)}")
    x, y = (raw(f"{d}/s.wav", "-f", "s16le") for d in (a, b)); import array; x, y = array.array("h", x), array.array("h", y)
    print(json.dumps({"worst": worst, "more_than_1": off, "frames": where, "sound_samples": [len(x), len(y)], "sound_worst": max((abs(p - q) for p, q in zip(x, y)), default=0) if x != y else 0}))
{"make": lambda: made(ARGV[5]), "look": lambda: look(*ARGV[5:8]), "same": lambda: same(*ARGV[5:7])}[ARGV[4]]()
