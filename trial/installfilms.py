# installfilms.py <0.6.0's folder> <new folder> <documents folder> <films folder>: made-up films for the installer check. The one in the documents folder is made with 0.6.0's own engine, as somebody's project from before the update.
import json, os, subprocess, sys

OLD, NEW, DOCS, FILMS = map(os.path.abspath, sys.argv[1:5])
for d in (DOCS + "/media", FILMS + "/media", FILMS + "/real/media"):
    os.makedirs(d, exist_ok=True)


def ff(*a):
    subprocess.run([NEW + "/ffmpeg.exe", "-v", "error", "-y", *a], check=True)


class Engine:
    def __init__(self, app, root, file):
        self.file, self.k = file, 0
        env = dict(os.environ, TOMADA_HOME=FILMS + "/home", PATH=app + os.pathsep + os.environ["PATH"])
        self.p = subprocess.Popen([app + "/tomada-mcp.exe", "--no-app", "--no-cache", "--root", root], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, encoding="utf-8", env=env)
        r = self.rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "films", "version": "1"}})
        print(file, "made with contract", r["result"]["serverInfo"]["contract"])
        self.say({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def say(self, m):
        self.p.stdin.write(json.dumps(m) + "\n")
        self.p.stdin.flush()

    def rpc(self, method, params):
        self.k += 1
        self.say({"jsonrpc": "2.0", "id": self.k, "method": method, "params": params})
        while True:
            r = json.loads(self.p.stdout.readline())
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


def make(app, root, name, width, height, body):
    e = Engine(app, root, name + ".toma")
    e.call("project_create", width=width, height=height, frame_rate="30")
    body(e, lambda f: e.call("media_import", path="media/" + f)["hash"])
    e.close()


for i, src in enumerate(("testsrc2", "testsrc")):
    ff("-f", "lavfi", "-i", f"{src}=s=640x360:r=30:d=4", "-f", "lavfi", "-i", f"sine=f={330 + 110 * i}:r=48000:d=4", "-af", "volume=0.3", "-c:v", "libx264", "-preset", "veryfast", "-g", "15", "-pix_fmt", "yuv420p", "-c:a", "aac", f"{FILMS}/media/n{i}.mp4")
ff("-f", "lavfi", "-i", "gradients=s=1920x1280:c0=0x88aacc:c1=0xeeccaa:d=1", "-frames:v", "1", f"{FILMS}/media/photo.jpg")
disc = "color=c=orange:s=640x360:r=30:d=4,format=yuva444p10le,geq=lum='lum(X,Y)':cb='cb(X,Y)':cr='cr(X,Y)':a='if(lt(hypot(X-320,Y-180),120),1023,0)'"
ff("-f", "lavfi", "-i", disc, "-c:v", "prores_ks", "-profile:v", "4", "-pix_fmt", "yuva444p10le", f"{FILMS}/media/disc-prores.mov")
ff("-i", f"{FILMS}/media/disc-prores.mov", "-c:v", "libvpx-vp9", "-pix_fmt", "yuva420p", "-deadline", "realtime", "-cpu-used", "8", f"{FILMS}/media/disc-vp9.webm")
ff("-f", "lavfi", "-i", "testsrc2=s=1280x720:r=30:d=78", "-f", "lavfi", "-i", "sine=f=220:r=48000:d=78", "-af", "volume=0.3", "-c:v", "libx264", "-preset", "veryfast", "-g", "30", "-pix_fmt", "yuv420p", "-c:a", "aac", f"{FILMS}/real/media/raw.mp4")
for name, hz, long in (("sub-boom", 60, 6), ("whoosh", 900, 1), ("riser-short-12", 500, 3)):
    ff("-f", "lavfi", "-i", f"sine=f={hz}:r=48000:d={long}", "-af", "volume=0.3", "-ac", "2", f"{FILMS}/real/media/{name}.wav")
for f in ("n0.mp4", "n1.mp4", "photo.jpg"):
    open(f"{DOCS}/media/{f}", "wb").write(open(f"{FILMS}/media/{f}", "rb").read())


def old(e, media):
    a, b, photo = media("n0.mp4"), media("n1.mp4"), media("photo.jpg")
    font = e.call("asset_import", path="DM Sans 700", kind="font")["hash"]
    v = lambda i, m, at, d, stream="video", **x: dict({"op": "add_clip", "id": i, "media": m, "stream": stream, "track": 0, "start": at, "source_in": 0, "duration": d}, **x)
    e.edit({"op": "set_project_name", "name": "From 060"}, v("v0", a, 0, 3), v("p", photo, 3, 2, framing="fill"), v("v1", b, 5, 3), v("a0", a, 0, 3, "audio"), v("a1", b, 5, 3, "audio"),
           {"op": "add_transition", "transition": "dissolve", "from": "v0", "to": "p", "before": "1/3", "after": "1/3"},
           {"op": "add_text", "id": "t", "text": "Made in 0.6.0", "font": font, "size_px": 44, "x": 320, "y": 300, "align": "center", "color": "#ffffff", "start": 1, "duration": 6},
           {"op": "set_keyframes", "layer": "t", "property": "opacity", "keys": [{"at": 0, "value": 0}, {"at": 1, "value": 1}]})


def texts(e, media):
    photo, font = media("photo.jpg"), e.call("asset_import", path="DM Sans 700", kind="font")["hash"]
    x = dict(font=font, x=640, align="center", color="#101820")
    e.edit({"op": "set_project_name", "name": "Texts"}, {"op": "add_clip", "id": "p", "media": photo, "stream": "video", "track": 0, "start": 0, "duration": 7, "framing": "fill"},
           dict(x, op="add_text", id="count", text="{number} %", number={"decimals": 0}, size_px=130, y=280, start=1, duration=5), {"op": "set_keyframes", "layer": "count", "property": "number", "keys": [{"at": 0, "value": 0}, {"at": 3, "value": 100, "ease": "ease_out"}]},
           dict(x, op="add_text", id="line", text="these five words land here", word_times=[0, "1/2", 1, "3/2", 2], size_px=70, y=560, start=2, duration=4))


def all_(e, media):
    m, d = media("n0.mp4"), [media("disc-prores.mov"), media("disc-vp9.webm")]
    e.edit({"op": "set_project_name", "name": "All"}, {"op": "add_clip", "id": "talk", "media": m, "stream": "video", "start": 0, "duration": 4, "sound": True},
           *[{"op": "add_clip", "id": f"disc{i}", "media": h, "stream": "video", "track": 1, "start": 2 * i, "source_in": 1, "duration": 2} for i, h in enumerate(d)],
           {"op": "add_cue", "id": "c1", "start": 0, "end": 2, "text": "Captions in your colours"}, {"op": "add_cue", "id": "c2", "start": 2, "end": 4, "text": "And the second one"})


clip = lambda i, m, stream, track, at, d, **x: dict({"op": "add_clip", "id": i, "media": m, "stream": stream, "track": track, "start": at, "source_in": 0, "duration": d}, **x)


def long(e, media):
    raw, boom, whoosh = media("raw.mp4"), media("sub-boom.wav"), media("whoosh.wav")
    e.edit({"op": "set_project_name", "name": "Long"}, *[clip(f"shot{i}", raw, "video", 0, 70 * i, 70, sound=0) for i in range(4)], *[clip(f"fx{i}", (boom, whoosh)[i % 2], "audio", 3, 9 * i, "4/5") for i in range(30)])
    e.edit({"op": "set_speed", "clip": "shot0", "duration": "2503/30", "pitch": "follow", "push": True})


def before(e, media):
    raw, music, font = media("raw.mp4"), media("riser-short-12.wav"), e.call("asset_import", path="DM Sans 700", kind="font")["hash"]
    e.edit({"op": "set_project_name", "name": "Before"}, clip("first", raw, "video", 0, 0, 4, sound=0), clip("second", raw, "video", 0, 4, 6, sound=0), clip("music", music, "audio", 2, 5, "5/2"),
           {"op": "add_text", "id": "title", "text": "The title", "font": font, "size_px": 90, "x": 640, "y": 200, "align": "center", "color": "#ffffff", "start": 5, "duration": 3}, {"op": "add_cue", "id": "said", "start": 6, "end": 8, "text": "A caption in the group"})
    e.edit({"op": "group_range", "group": "the part", "clips": ["second", "music"], "cues": ["said"], "layers": ["title"]})


make(OLD, DOCS, "From-060", 640, 360, old)
make(OLD, FILMS, "Texts", 1280, 720, texts)
make(OLD, FILMS, "All", 1280, 720, all_)
make(OLD, FILMS + "/real", "Long", 1280, 720, long)
make(OLD, FILMS + "/real", "Before", 1280, 720, before)
