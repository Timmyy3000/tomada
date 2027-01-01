"""hear.py <programs> <folder>: the film for "Hear the film": a voice that says which second it is by its pitch, music through all of it, a scene without sound, one with a tone of its own that changes at 3 s, one shown only from 4 to 8 s."""
import array, math, os, sys, wave
A, ROOT = sys.argv[1:3]; sys.argv = ["fixes.py", "none", A, A, os.environ.get("TEMP", ".")]
s = open(os.path.dirname(os.path.abspath(__file__)) + "/fixes.py", encoding="utf8").read(); exec(s[:s.rindex("os.makedirs(WORK, exist_ok=True)")])
def tones(name, sec, hz, level):
    """`hz(second)` for each second, without a jump where it changes."""
    a, p = array.array("h"), 0.0
    for n in range(sec * 48000): p += 2 * math.pi * hz(n // 48000) / 48000; v = round(level * 32767 * math.sin(p)); a.extend((v, v))
    with wave.open(f"{ROOT}/{name}.wav", "wb") as w: w.setnchannels(2); w.setsampwidth(2); w.setframerate(48000); w.writeframes(a.tobytes())
os.makedirs(ROOT, exist_ok=True); tones("voice", 20, lambda k: 900 + 100 * k, .15); tones("music", 20, lambda k: 220, .15); tones("own", 8, lambda k: 500 if k < 3 else 600, .15); tones("middle", 12, lambda k: 700 if k < 6 else 800, .15)
ff("-f", "lavfi", "-i", "testsrc2=s=1280x720:r=24", "-t", 4, "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p", ROOT + "/small.mp4")
e = Engine(NEW, ROOT); f = "hear.toma"; e.call("project_create", f, width=1280, height=720, frame_rate="24"); h = {n: e.call("media_import", f, path=n)["hash"] for n in ("voice.wav", "music.wav", "own.wav", "middle.wav", "small.mp4")}
def ok(*ops, **k):
    got, why = e.ask("edit_apply", f, expected_revision=e.head(f), ops=list(ops), **k)
    if got is None: raise SystemExit(why[:900])
for i, long, colour in ((1, 8, "#aa3030"), (2, 8, "#30aa30"), (3, 12, "#3030aa")):
    ok({"op": "set_sequence", "id": f"s{i}", "name": ["Without sound", "Own tone", "Only the middle"][i - 1]})
    own = [] if i == 1 else [{"op": "add_clip", "id": "own", "media": h["own.wav" if i == 2 else "middle.wav"], "stream": "audio", "track": 0, "start": 0, "duration": long}]
    rows = [{"op": "add_clip", "id": f"v{t}", "media": h["small.mp4"], "stream": "video", "track": t, "start": f"{t}/2", "duration": 2} for t in range(7)] if i == 1 else []
    ok({"op": "add_vector", "id": "back", "path": "M0 0H1280V720H0Z", "fill": colour, "start": 0, "duration": long}, {"op": "add_vector", "id": "box", "path": "M0 0H160V160H0Z", "fill": "#ffffff", "x": 60, "y": 280, "start": 0, "duration": long}, {"op": "set_keyframes", "layer": "box", "property": "position", "keys": [{"at": 0, "value": {"x": 60, "y": 280}}, {"at": long, "value": {"x": 60 + 130 * long if long == 8 else 1060, "y": 280}}]}, *own, *rows, sequence=f"s{i}")
ok(*({"op": "add_clip", "id": f"c{i}", "media": f"sequence:s{i}", "stream": "video", "track": 0, "start": at, "duration": d, "source_in": src, **({"sound": True} if i > 1 else {})} for i, at, d, src in ((1, 0, 8, 0), (2, 8, 8, 0), (3, 16, 4, 4))),
   {"op": "add_clip", "id": "voice", "media": h["voice.wav"], "stream": "audio", "track": 1, "start": 0, "duration": 20}, {"op": "add_clip", "id": "music", "media": h["music.wav"], "stream": "audio", "track": 2, "start": 0, "duration": 20})
ok({"op": "set_track", "track": 1, "role": "voiceover"}, {"op": "set_track", "track": 2, "role": "music"})
e.call("render_png", f, frame=440, output="there.png", overwrite=True); e.close(); print("made")
