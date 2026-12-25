# films.py <app folder> <films folder> [speech.wav]: made-up films for the trial: Tone (sound through edits), Group (fades compared with the export), Speech (with a recording).
import json, os, subprocess, sys
from fractions import Fraction

APP, OUT = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2])
os.makedirs(OUT + "/media", exist_ok=True)
FF = APP + "/ffmpeg.exe"


def ff(*a):
    subprocess.run([FF, "-v", "error", "-y", "-threads", "4", *a], check=True, creationflags=0x4000 if os.name == "nt" else 0)


class Engine:
    def __init__(self, file):
        self.file, self.k = file, 0
        env = dict(os.environ, TOMADA_HOME=OUT + "/home", PATH=APP + os.pathsep + os.environ["PATH"])
        self.p = subprocess.Popen([APP + "/tomada-mcp.exe", "--no-app", "--root", OUT], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, encoding="utf-8", env=env, creationflags=0x4000)
        self.rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "films", "version": "1"}})
        self.say({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def say(self, m):
        self.p.stdin.write(json.dumps(m) + "\n")
        self.p.stdin.flush()

    def rpc(self, method, params):
        self.k += 1
        self.say({"jsonrpc": "2.0", "id": self.k, "method": method, "params": params})
        while True:
            line = self.p.stdout.readline()
            if not line:
                raise SystemExit("the engine ended")
            r = json.loads(line)
            if r.get("id") == self.k:
                return r

    def call(self, tool, **a):
        r = self.rpc("tools/call", {"name": tool, "arguments": dict(a, project=self.file)})["result"]
        if r.get("isError"):
            raise SystemExit(f"{tool}: {r['content'][0]['text'][:900]}")
        return r.get("structuredContent") or json.loads(r["content"][0]["text"])

    def edit(self, *ops):
        return self.call("edit_apply", expected_revision=self.call("project_status")["head_revision"], ops=list(ops))

    def close(self):
        self.p.stdin.close()
        self.p.wait(20)


def film(name, *media):
    for x in ("", "-wal", "-shm"):
        if os.path.exists(f"{OUT}/{name}.toma{x}"):
            os.remove(f"{OUT}/{name}.toma{x}")
    e = Engine(name + ".toma")
    e.call("project_create", width=1280, height=720, frame_rate="30")
    return e, [e.call("media_import", path="media/" + m)["hash"] for m in media], e.call("asset_import", path="DM Sans 700", kind="font")["hash"]


def words(font, id, text, start, duration, **more):
    return {"op": "add_text", "id": id, "text": text, "font": font, "size_px": 70, "x": 640, "y": 600, "align": "center", "color": "#ffffff", "start": start, "duration": duration, **more}


if sys.argv[3:4] == ["talk"]:
    # Two minutes of an interview with ums and pauses, a title, and music under it: a high tone, which no voice covers.
    ff("-f", "lavfi", "-i", "testsrc2=s=1280x720:r=30:d=120", "-ss", "30", "-t", "120", "-i", sys.argv[4], "-map", "0:v", "-map", "1:a", "-ac", "1", "-ar", "48000", "-c:v", "libx264", "-preset", "veryfast", "-g", "15", "-c:a", "aac", "-b:a", "192k", OUT + "/media/interview.mp4")
    ff("-f", "lavfi", "-i", "sine=f=10000:r=48000:d=125", "-af", "volume=0.4", "-ac", "2", "-c:a", "pcm_s16le", OUT + "/media/music.wav")
    e, (talk, music), font = film("Talk", "interview.mp4", "music.wav")
    e.edit({"op": "set_project_name", "name": "Talk"}, {"op": "add_clip", "id": "talk", "media": talk, "stream": "video", "track": 0, "start": 0, "source_in": 0, "duration": 119, "sound": True},
           {"op": "add_clip", "id": "music", "media": music, "stream": "audio", "track": 3, "start": 0, "source_in": 0, "duration": 119}, {"op": "set_track", "track": 3, "role": "music"}, words(font, "title", "Over these words", 70, 6))
    print("Talk:", [(c["id"], c["track"], c["start"], c["duration"]) for c in e.call("project_status", detail="full")["state"]["timeline"]["clips"]])
    e.close()
    # The same talk already cut, where speech_tighten cut it. CutMixed has a second at double speed after its end: with such a clip the app plays the engine's mix, not media elements.
    OUTS = [(6138, 8271), (43430, 43730), (67480, 68680), (81630, 81850), (82986, 85753), (92710, 93020), (111390, 111623)]
    os.makedirs(OUT + "/exports", exist_ok=True)
    for name in ("Cut", "CutMixed"):
        e, (talk, music), font = film(name, "interview.mp4", "music.wav")
        e.edit({"op": "set_project_name", "name": name}, {"op": "add_clip", "id": "talk", "media": talk, "stream": "video", "track": 0, "start": 0, "source_in": 0, "duration": 119, "sound": True},
               {"op": "add_clip", "id": "music", "media": music, "stream": "audio", "track": 3, "start": 0, "source_in": 0, "duration": 119}, {"op": "set_track", "track": 3, "role": "music"}, words(font, "title", "Over these words", 70, 6),
               *[{"op": "add_cue", "id": f"q{i}", "start": f"{i * 9}/10", "end": f"{i * 9 + 8}/10", "text": f"some words {i}"} for i in range(130)])
        e.edit({"op": "take_out", "stretches": [[f"{a}/1000", f"{b}/1000"] for a, b in OUTS], "clips": ["talk"]})
        if name == "CutMixed":
            e.edit({"op": "add_clip", "id": "fast", "media": music, "stream": "audio", "track": 4, "start": 114, "source_in": 0, "duration": 2})
            e.edit({"op": "set_speed", "clip": "fast", "speed": "2"})
        clips = e.call("project_status", detail="full")["state"]["timeline"]["clips"]
        cuts = sorted({float(Fraction(str(c["start"]))) for c in clips if c["stream"] == "video"} - {0.0})
        print(name + ":", "cuts at", [round(c, 3) for c in cuts])
        json.dump(cuts, open(f"{OUT}/exports/{name}.json", "w"))
        e.call("render_audio", output=f"exports/{name}.wav", overwrite=True)
        e.close()
    sys.exit()

# Pure tones: whatever isn't one is a click.
ff("-f", "lavfi", "-i", "testsrc2=s=1280x720:r=30:d=40", "-f", "lavfi", "-i", "sine=f=440:r=48000:d=40", "-af", "volume=0.5", "-ac", "2", "-c:v", "libx264", "-preset", "veryfast", "-g", "15", "-c:a", "pcm_s16le", OUT + "/media/tone.mov")
ff("-f", "lavfi", "-i", "sine=f=1000:r=48000:d=70", "-af", "volume=0.5", "-ac", "2", "-c:a", "pcm_s16le", OUT + "/media/hum.wav")
for i, (src, hue) in enumerate((("testsrc2", 0), ("smptehdbars", 0), ("testsrc", 0))):
    ff("-f", "lavfi", "-i", f"{src}=s=1280x720:r=30:d=6", "-c:v", "libx264", "-preset", "veryfast", "-g", "15", "-pix_fmt", "yuv420p", "-colorspace", "bt709", f"{OUT}/media/g{i}.mp4")

e, (tone, hum), font = film("Tone", "tone.mov", "hum.wav")
e.edit({"op": "set_project_name", "name": "Tone"}, {"op": "add_clip", "id": "v", "media": tone, "stream": "video", "track": 0, "start": 0, "source_in": 0, "duration": 30, "sound": 0},
       {"op": "add_clip", "id": "hum", "media": hum, "stream": "audio", "track": 1, "start": 0, "source_in": 0, "duration": 60}, words(font, "line", "Before the edit", 0, 60))
e.edit({"op": "set_speed", "clip": "v", "speed": "1/2"})
print("Tone:", [(c["id"], c["track"], c["start"], c["duration"], c.get("speed")) for c in e.call("project_status", detail="full")["state"]["timeline"]["clips"]])
e.close()

e, g, font = film("Group", "g0.mp4", "g1.mp4", "g2.mp4")
clip = lambda i, at: {"op": "add_clip", "id": f"c{i}", "media": g[i], "stream": "video", "track": 0, "start": at, "source_in": 0, "duration": 4}
e.edit({"op": "set_project_name", "name": "Group"}, *[clip(i, 4 * i) for i in range(3)], *[words(font, f"t{i}", f"Part {i + 1}", 4 * i, 4) for i in range(3)])
for i, name in enumerate(("fades", "blurs", "moves")):
    e.edit({"op": "group_range", "group": name, "start": 4 * i, "end": 4 * i + 4})
key = lambda at, value, ease="linear": {"at": at, "value": value, "ease": ease}
e.edit({"op": "set_group", "group": "fades", "keyframes": [{"property": "opacity", "keys": [key(1, 1), key(3, 0.2)]}]})
e.edit({"op": "add_effect", "group": "blurs", "effect": "blur", "radius": 24, "id": "soft"})
e.edit({"op": "set_group", "group": "moves", "keyframes": [{"property": "position", "keys": [key(8, {"x": -300, "y": 0}), key(10, {"x": 300, "y": 0})]}, {"property": "scale", "keys": [key(8, 0.5), key(10, 0.8)]}]})
e.edit({"op": "set_shutter", "group": "moves", "shutter": 180})
os.makedirs(OUT + "/exports", exist_ok=True)
for f in (15, 75, 180, 270):
    e.call("render_png", frame=f, output=f"exports/group-{f}.png", overwrite=True)
print("Group: exported frames 15, 75, 180, 270")
e.close()

if len(sys.argv) > 3:
    ff("-f", "lavfi", "-i", "color=c=0x203040:s=1280x720:r=30:d=60", "-i", sys.argv[3], "-shortest", "-c:v", "libx264", "-preset", "veryfast", "-c:a", "aac", OUT + "/media/talk.mp4")
    e, (talk,), font = film("Speech", "talk.mp4")
    d = e.call("project_status", detail="full")["media"][0]
    long = d["info"]["audio"]["end"] if "info" in d else d["audio"]["end"]
    n, _, m = str(long).partition("/")
    e.edit({"op": "set_project_name", "name": "Speech"}, {"op": "add_clip", "id": "talk", "media": talk, "stream": "video", "track": 0, "start": 0, "source_in": 0, "duration": int(int(n) / int(m or 1)), "sound": 0})
    print("Speech:", long, "s of a recording")
    e.close()
