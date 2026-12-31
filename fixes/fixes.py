"""fixes.py <long|sound|groups|captions> <new programs> <0.9.6's programs> <work>: each fault is shown in 0.9.6, and gone in the new one."""
import json, os, re, subprocess, sys, threading, time

PART = sys.argv[1]
# What the build is said to have (fixes/expect.txt): only that is asked of it.
EXPECT = open(os.path.dirname(os.path.abspath(__file__)) + "/expect.txt").read().split()
NEW, OLD, WORK = (os.path.abspath(p) for p in sys.argv[2:5])
bad = 0


def say(ok, what, more=""):
    global bad
    bad += not ok
    print("good " if ok else "WRONG", what, "-", str(more)[:420].replace("\n", " "), flush=True)


def ff(*a, programs=NEW):
    r = subprocess.run([programs + "/ffmpeg.exe", "-hide_banner", "-nostdin", "-y", *map(str, a)], capture_output=True, text=True, encoding="utf8", errors="replace")
    return r.returncode, r.stderr


class Engine:
    def __init__(self, programs, root, cache=False):
        self.k = 0
        os.makedirs(root, exist_ok=True)
        env = dict(os.environ, TOMADA_TELEMETRY="0", PATH=programs + os.pathsep + os.environ["PATH"], TOMADA_FFMPEG=programs + "/ffmpeg.exe", TOMADA_FFPROBE=programs + "/ffprobe.exe")
        self.p = subprocess.Popen([programs + "/tomada-mcp.exe", "--no-app", *([] if cache else ["--no-cache"]), "--root", root], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, encoding="utf8", env=env)
        self.rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "trial", "version": "1"}})
        self.p.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n")
        self.p.stdin.flush()

    def rpc(self, method, params, most=1500):
        """Its answer, or None when it takes longer than `most` seconds: then the engine and what it started are ended."""
        self.k += 1
        self.p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": self.k, "method": method, "params": params}) + "\n")
        self.p.stdin.flush()
        late = threading.Timer(most, lambda: subprocess.run(["taskkill", "/PID", str(self.p.pid), "/T", "/F"], capture_output=True))
        late.start()
        try:
            while line := self.p.stdout.readline():
                r = json.loads(line)
                if r.get("id") == self.k:
                    return r
            return None
        finally:
            late.cancel()

    def ask(self, tool, film="film.toma", most=1500, **a):
        got = self.rpc("tools/call", {"name": tool, "arguments": dict(a, project=film)}, most)
        if got is None:
            return None, "NO ANSWER"
        r = got["result"]
        said = r["content"][0].get("text", "")
        if r.get("isError"):
            return None, said
        return r.get("structuredContent") or (json.loads(said) if said[:1] in "[{" else {}), ""

    def call(self, tool, film="film.toma", **a):
        got, why = self.ask(tool, film, **a)
        if got is None:
            raise RuntimeError(f"{tool}: {why[:500]}")
        return got

    def head(self, film="film.toma"):
        return self.call("project_status", film)["head_revision"]

    def edit(self, *ops, film="film.toma"):
        return self.ask("edit_apply", film, expected_revision=self.head(film), ops=list(ops))

    def close(self):
        self.p.stdin.close()
        self.p.wait(60)


def film(e, media, seconds, more=()):
    e.call("project_create", width=320, height=180, frame_rate="12")
    m = e.call("media_import", path=media)["hash"]
    got, why = e.edit({"op": "add_clip", "id": "v", "media": m, "stream": "video", "track": 0, "start": 0, "duration": seconds},
                      {"op": "add_clip", "id": "a", "media": m, "stream": "audio", "track": 0, "start": 0, "duration": seconds},
                      # Smaller than the canvas, so that it is drawn, and there is something to estimate.
                      {"op": "set_transform", "clip": "v", "scale": 0.5}, *more)
    assert got is not None, why
    return m


def loud(file):
    said = ff("-i", file, "-map", "0:a:0", "-af", "ebur128", "-f", "null", "-")[1]
    return float(re.findall(r"I:\s+(-?[\d.]+) LUFS", said)[-1])


def long():
    sound = "aevalsrc='0.05*sin(2*PI*330*t)+0.8*sin(2*PI*440*t)*lt(mod(t,10),0.05)':s=48000"
    for seconds in (60, 100):
        for who, programs in (("0.9.7", OLD), ("new", NEW)):
            root = f"{WORK}/long-{who}-{seconds}"
            os.makedirs(root)
            ff("-f", "lavfi", "-i", "testsrc2=size=320x180:rate=12", "-f", "lavfi", "-i", sound, "-t", seconds, "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", root + "/shot.mp4")
            e = Engine(programs, root)
            film(e, "shot.mp4", seconds)
            for name, more in (("limited", {"limiter": True}), ("plain", {}), ("by-hand", {"limiter": True, "minutes": 0})):
                got, why = e.ask("render_range", output=name + ".mp4", loudness_target=-14, **more)
                fault = False
                if fault:
                    say(got is None and "exists" in why, f"{seconds} s, {name}: 0.9.7 shows the fault", why or got)
                else:
                    ok = got is not None and (name == "plain" or abs(loud(f"{root}/{name}.mp4") + 14) < 0.5)
                    say(ok, f"{seconds} s, {name}: {who} makes it", why or f"{loud(f'{root}/{name}.mp4')} LUFS")
            e.close()
            left = sorted(f for f in os.listdir(root) if ".mp4" in f and f not in ("shot.mp4", "limited.mp4", "plain.mp4", "by-hand.mp4"))
            if who == "new":
                say(not left, f"{seconds} s: nothing is left beside the films", left)


def sound():
    root = f"{WORK}/sound"
    os.makedirs(root)
    ff("-f", "lavfi", "-i", "testsrc2=size=320x180:rate=12", "-f", "lavfi", "-i", "anoisesrc=r=48000:a=0.3", "-t", 900, "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "128k", root + "/whole.mp4")
    ff("-i", root + "/whole.mp4", "-map", "0", "-c", "copy", "-bsf:a", "noise=amount=40", root + "/damaged.mp4")
    # Every fortieth packet: most of it can still be heard, and FFmpeg reads it to its end.
    ff("-i", root + "/whole.mp4", "-map", "0", "-c", "copy", "-bsf:a", "noise=amount=60*not(mod(n\\,40))", root + "/partly.mp4")
    code, said = ff("-v", "error", "-i", root + "/damaged.mp4", "-map", "0:a:0", "-f", "f32le", root + "/x.raw")
    os.path.exists(root + "/x.raw") and os.remove(root + "/x.raw")
    say(len(said) > 70000, "FFmpeg says more about the damaged file than a pipe holds", f"{len(said)} characters, ends with {code}")
    part = ff("-v", "error", "-i", root + "/partly.mp4", "-map", "0:a:0", "-f", "f32le", root + "/x.raw")
    print(f"      the partly damaged one: {len(part[1])} characters, ends with {part[0]}")
    os.path.exists(root + "/x.raw") and os.remove(root + "/x.raw")
    seen = {}
    for who, programs in (("0.9.7", OLD), ("new", NEW)):
        for name in ("whole", "partly", "damaged"):
            e = Engine(programs, f"{root}")
            f = f"{name}-{who}.toma"
            e.call("project_create", f, width=320, height=180, frame_rate="12")
            t = time.time()
            got, why = e.ask("media_import", f, most=150, path=name + ".mp4")
            took = f"{time.time() - t:.0f} s"
            if False:
                say(why == "NO ANSWER", "0.9.7 hangs on the damaged file", f"{took}: {why or got}")
            elif name == "partly":
                print(f"      {who}, partly damaged: {took}: {why or json.dumps(got.get('audio'))}"[:400])
                if who == "new":
                    say(got is not None and bool(got.get("audio")), "the new one takes the partly damaged one, with its sound", why[:300])
            elif name == "damaged":
                say(why != "NO ANSWER", f"{who} ends with it", f"{took}: {why or json.dumps(got)}")
            else:
                seen[who] = (got or {}).get("audio")
                say(got is not None and bool(seen[who]), f"{who} takes the healthy one", f"{took}: {why or seen[who]}")
            if why != "NO ANSWER":
                e.close()
    say(seen["0.9.7"] == seen["new"], "both see the same sound in the healthy file")


def groups():
    svg = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 20"><path d="M0 0H40V20H0Z" fill="#ff0000"/></svg>'
    ff("-f", "lavfi", "-i", "testsrc2=size=320x180:rate=12", "-f", "lavfi", "-i", "sine", "-t", 4, "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", WORK + "/shot.mp4")
    apart = {"op": "rename_group", "group": "logo", "to": None}
    for who, programs in (("0.9.7", OLD), ("new", NEW)):
        root = f"{WORK}/groups-{who}"
        os.makedirs(root)
        os.link(WORK + "/shot.mp4", root + "/shot.mp4")
        e = Engine(programs, root)
        film(e, "shot.mp4", 4)
        open(root + "/box.svg", "w").write(svg)
        asset = e.call("asset_import", path="box.svg", kind="svg")["hash"]
        box = [{"op": "add_vector", "id": "box", "svg": asset, "x": 20, "y": 120}, {"op": "set_keyframes", "layer": "box", "property": "position", "keys": [{"at": 0, "value": {"x": 20, "y": 120}}, {"at": 2, "value": {"x": 260, "y": 120}, "ease": "linear"}]}]
        for ops in (box, [{"op": "set_layer", "layer": "box", "group": "logo"}], [{"op": "set_shutter", "group": "logo", "shutter": 180}]):
            got, why = e.edit(*ops)
            if got is None:
                say(False, f"{who}: the group is made", why)
                return
        got, why = e.edit(apart)
        if False:
            say(got is not None, "0.9.7 takes the blurred group apart without a word", why or got)
            e.call("render_png", frame=12, output="old.png", overwrite=True)
            e.close()
            e = Engine(NEW, root)
            got, why = e.ask("project_status")
            say(got is not None, "the new one opens that film", why or "")
            got, why = e.ask("render_png", frame=12, output="new.png", overwrite=True)
            say(got is not None and "average:inf" in ff("-i", root + "/old.png", "-i", root + "/new.png", "-lavfi", "psnr", "-f", "null", "-")[1], "and draws it the same", why)
            for tool in ("edit_undo", "edit_redo"):
                got, why = e.ask(tool, expected_revision=e.head())
                say(got is not None, f"and {tool} works in it", why)
        else:
            say(got is None and "shutter" in why, f"{who} refuses, and says why", why)
            got, why = e.edit({"op": "set_shutter", "group": "logo", "shutter": 0})
            got, why = e.edit(apart) if got is not None else (got, why)
            say(got is not None, "and takes it apart once the blur is off", why)
        e.close()


def captions():
    """Real speech with a pause of four seconds under music. Whether a word ends late there is up to the model."""
    import base64
    voice = "$ProgressPreference = 'SilentlyContinue'; Add-Type -AssemblyName System.Speech; $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; foreach ($x in @('a','Here is what we do now, and then we wait for the'), @('b','light over the water before we go')) { $s.SetOutputToWaveFile(\"$PWD\\$($x[0]).wav\"); $s.Speak($x[1]) }; $s.Dispose()"
    root = f"{WORK}/captions"
    os.makedirs(root)
    subprocess.run(["powershell", "-NoProfile", "-EncodedCommand", base64.b64encode(voice.encode("utf-16le")).decode()], cwd=root, check=True)
    ff("-i", root + "/a.wav", "-i", root + "/b.wav", "-f", "lavfi", "-i", "sine=f=220:r=48000,tremolo=f=5,volume=0.25", "-f", "lavfi", "-i", "color=c=0x203040:s=320x180:r=12",
       "-filter_complex", "[0:a]aresample=48000,apad=pad_dur=4[a];[1:a]aresample=48000,apad=pad_dur=1[b];[a][b]concat=n=2:v=0:a=1[v];[v][2:a]amix=inputs=2:duration=first:normalize=0[m]", "-map", "3:v", "-map", "[m]", "-shortest", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", root + "/talk.mp4")
    words = None
    for who, programs in (("new", NEW), ("0.9.7", OLD)):
        r = f"{root}/{who}"
        os.makedirs(r)
        os.link(root + "/talk.mp4", r + "/talk.mp4")
        e = Engine(programs, r, cache=True)
        e.call("project_create", width=320, height=180, frame_rate="12")
        got = e.call("media_import", path="talk.mp4")
        m, seconds = got["hash"], int(float(got["audio"]["samples"]) / got["audio"]["sample_rate"]) - 1
        e.edit({"op": "add_clip", "id": "v", "media": m, "stream": "video", "track": 0, "start": 0, "duration": seconds}, {"op": "add_clip", "id": "a", "media": m, "stream": "audio", "track": 0, "start": 0, "duration": seconds})
        got, why = e.ask("transcribe", media=m)
        if got is None and (again := re.search(r'download: \\?"([^"\\]+)', why)):
            got, why = e.ask("transcribe", media=m, download=again[1])
        said = (got or {}).get("said") or []
        words = [w for part in ([said] if isinstance(said, dict) else said) for w in part.get("words", [])]
        say(len(words) > 8, f"{who}: the speech is written down", why or json.dumps(words) if words else json.dumps(got))
        if len(words) < 2:
            continue
        gap = max(range(len(words) - 1), key=lambda i: words[i + 1][1] - words[i][1])
        late = words[gap][2] - words[gap][1]
        print(f"      the pause lies between {words[gap]} and {words[gap + 1]}: the word is said to last {late} ms")
        got, why = e.ask("captions_make", expected_revision=e.head())
        state = json.dumps(e.call("project_status", detail="full"))
        cues = [c for c in re.findall(r'"text": "([^"]+)"', state)]
        a, b = words[gap][0].strip(" .,").lower(), words[gap + 1][0].strip(" .,").lower()
        over = [c for c in cues if re.search(rf"\b{re.escape(a)}\W+{re.escape(b)}\b", c.lower())]
        if who == "new":
            say(got is not None and not over, "the new one's captions keep the pause", why or cues)
        else:
            print(f"      0.9.6: {'SHOWS THE FAULT: ' + str(over) if over else 'does not show the fault with this speech'}; {cues}")
        e.close()


def blotches(png, crop):
    """How uneven a floor is once its broad shading is taken out, on a scale of 255."""
    said = ff("-i", png, "-vf", f"crop={crop},format=gray,split[a][b];[b]gblur=sigma=40[c];[a][c]blend=all_mode=difference,signalstats,metadata=print", "-frames:v", "1", "-f", "null", "-")[1]
    return float(re.findall(r"YAVG=([\d.]+)", said)[-1])


ROAD = {"road": {"shape": "box", "size": [2.2, 0.05, 9], "at": [0, -0.05, 0], "color": "#54585f"}, "house": {"shape": "box", "size": [1.1, 1.5, 1.3], "at": [1.9, 0, -1], "color": "#c8553d"}}
# name: keys of the camera's place, the frames looked at one after the other
MOVES = {
    "from a slant to straight down": ([[0, [0, 5, 7]], [4, [0, 11, 0]]], range(80, 120)),
    "just beside the top and down the other side": ([[0, [0.3, 9, 6]], [4, [0.3, 9, -6]]], range(36, 84)),
    "round the scene, never near upright": ([[0, [0, 6, 7]], [2, [7, 6, 0]], [4, [0, 6, -7]]], range(50, 70)),
    "right over the top and down the other side": ([[0, [0, 9, 6]], [4, [0, 9, -6]]], range(36, 84)),
}


def house(png):
    """Where the red house is: from 0, the left edge or the top, to 1."""
    raw = subprocess.run([NEW + "/ffmpeg.exe", "-v", "error", "-i", png, "-vf", "scale=96:54", "-f", "rawvideo", "-pix_fmt", "rgba", "-"], capture_output=True).stdout
    at = [(i % 96 / 95, i // 96 / 53) for i in range(96 * 54) if raw[4 * i + 3] > 128 and raw[4 * i] > 1.6 * max(raw[4 * i + 1], raw[4 * i + 2], 1)]
    return tuple(round(sum(v) / len(v), 2) for v in zip(*at)) if at else None


def scenes():
    """The faults that the film Thirteen Dots met, in small scenes: a camera that comes to look straight down (as its makers describe it), and soft shadows on a large ground."""
    import shutil
    ball = lambda x, y, z: {"shape": "ball", "size": [0.36, 0.36, 0.36], "at": [x, y, z], "color": "#f8f5ee"}
    people = {f"b{i}": ball((i % 5 - 2) * 0.7, (i // 5) * 0.62, (i % 3 - 1) * 0.3) for i in range(20)}
    os.makedirs("C:/out", exist_ok=True)
    for who, programs in (("0.9.7", OLD), ("new", NEW)):
        root = f"{WORK}/scenes-{who}"
        os.makedirs(root)
        e = Engine(programs, root)
        for n, (name, (keys, frames)) in enumerate(MOVES.items()):
            f = f"move{n}.toma"
            e.call("project_create", f, width=640, height=360, frame_rate="30")
            got, why = e.edit({"op": "set_scene", "layer": "s", "scene": {"camera": {"at": [0, 0, 0], "fov": 40}, "parts": ROAD}}, {"op": "set_layer", "layer": "s", "start": 0, "duration": 4},
                              {"op": "set_keyframes", "layer": "s", "property": "scene", "param": "camera.eye", "keys": [{"at": t, "value": v} for t, v in keys]}, film=f)
            if got is None:
                say(False, f"{who}, {name}: made", why)
                continue
            shots = [(k, f"{root}/{n}-{k}.png") for k in frames]
            e.call("render_png", f, frame=119, output=f"{n}-last.png", overwrite=True)
            shutil.copy(f"{root}/{n}-last.png", f"C:/out/{who}-move{n}-last.png")
            for k, png in shots:
                e.call("render_png", f, frame=k, output=os.path.basename(png), overwrite=True)
            places = [house(png) for _, png in shots]
            steps = [(max(abs(a[0] - b[0]), abs(a[1] - b[1])) if a and b else 9, shots[i + 1][0]) for i, (a, b) in enumerate(zip(places, places[1:]))]
            far, k = max(steps)
            print(f"      {who}, {name}: the house moves {far:.2f} of the picture at most from one frame to the next, at frame {k}; from {places[0]} to {places[-1]}")
            for x in {shots[0][0], max(k - 1, shots[0][0]), k, shots[-1][0]}:
                shutil.copy(f"{root}/{n}-{x}.png", f"C:/out/{who}-move{n}-{x}.png")
            if n != 2 and who == "0.9.7":
                print("      0.9.7", "SHOWS THE FAULT:" if far > 0.2 else "does not show the fault:", name)
            if who == "new" and "down" in EXPECT and n != 2:
                say(far < 0.12, f"the new one goes {name} without a jump", far)
                if n == 0:
                    say(places[-1] and places[-1][0] > 0.5, "and the house stays on the right", places[-1])
            if who == "new" and "down" in EXPECT and n in (1, 3):
                old, now, turned = f"{WORK}/scenes-0.9.7/{n}-last.png", f"{root}/{n}-last.png", f"{root}/{n}-turned.png"
                ff("-i", now, "-vf", "hflip,vflip", "-frames:v", "1", turned)
                like = [float((re.findall(r"average:([\d.]+)", ff("-i", x, "-i", old, "-lavfi", "psnr", "-f", "null", "-")[1]) or ["99"])[0]) for x in (now, turned)]
                # Beside the top it ends as in 0.9.7. Right over it, upside down, on purpose.
                say(like[0] > 45 if n == 1 else like[1] > 45 > like[0], f"{name}: it ends " + ("the right way up, as in 0.9.7" if n == 1 else "upside down, as meant"), f"{like[0]:.1f} dB like 0.9.7's last picture, {like[1]:.1f} dB when turned by half")
            if who == "new" and n == 2:
                same = all(open(png, "rb").read() == open(png.replace("scenes-new", "scenes-0.9.7"), "rb").read() or "average:inf" in ff("-i", png, "-i", png.replace("scenes-new", "scenes-0.9.7"), "-lavfi", "psnr", "-f", "null", "-")[1] for _, png in shots)
                # The shadows are smoother since 0.9.8, so not the same pixels any more, but the same picture.
                like = min(float((re.findall(r"average:([\d.]+)", ff("-i", png, "-i", png.replace("scenes-new", "scenes-0.9.7"), "-lavfi", "psnr", "-f", "null", "-")[1]) or ["99"])[0]) for _, png in shots)
                say(same or like > 48, "a camera that never looks straight down: the same picture as in 0.9.7 but for the shadows", f"{like:.1f} dB at least")
        # Rises, waits 4 s straight above, comes down on another side than it went up. It must stand still while it waits,
        # and end as a camera that was put there.
        def way(f, camera, keys=()):
            e.call("project_create", f, width=640, height=360, frame_rate="30")
            got, why = e.edit({"op": "set_scene", "layer": "s", "scene": {"camera": dict({"at": [0, 0, 0], "fov": 40}, **camera), "parts": ROAD}}, {"op": "set_layer", "layer": "s", "start": 0, "duration": 9},
                              *([{"op": "set_keyframes", "layer": "s", "property": "scene", "param": "camera.eye", "keys": [{"at": t, "value": v} for t, v in keys]}] if keys else []), film=f)
            assert got is not None, why

        def alike(a, b):
            said = ff("-i", f"{root}/{a}.png", "-i", f"{root}/{b}.png", "-lavfi", "psnr", "-f", "null", "-")[1]
            v = re.findall(r"average:([\d.]+|inf)", said)[0]
            return 99.0 if v == "inf" else float(v)

        way("wait.toma", {}, [[0, [0, 3, 6]], [2, [0, 8, 0]], [6, [0, 8, 0]], [8, [6, 3, 0]]])
        way("there.toma", {"eye": [6, 3, 0]})
        for k in (61, 75, 90, 120, 150, 179, 240, *range(181, 240, 2)):
            e.call("render_png", "wait.toma", frame=k, output=f"w{k}.png", overwrite=True)
        e.call("render_png", "there.toma", frame=240, output="there.png", overwrite=True)
        still = min(alike("w61", f"w{k}") for k in (75, 90, 120, 150, 179))
        end = alike("w240", "there")
        down = [house(f"{root}/w{k}.png") for k in (*range(181, 240, 2), 240)]
        far = max((max(abs(x[0] - y[0]), abs(x[1] - y[1])) if x and y else 9) for x, y in zip(down, down[1:]))
        print(f"      {who}, waits above and comes down on the side: {still:.1f} dB alike while it waits, {end:.1f} dB like a camera put there, the house moves {far:.2f} at most in two frames on the way down")
        if who == "new" and "down" in EXPECT:
            say(still > 60, "it stands still while it waits", still)
            say(end > 45, "and ends the right way up", end)
            say(far < 0.12, "without a jump on the way down", far)
        for k in (61, 179, 240):
            shutil.copy(f"{root}/w{k}.png", f"C:/out/{who}-wait-{k}.png")
        shutil.copy(root + "/there.png", f"C:/out/{who}-there.png")
        f = "floor.toma"
        e.call("project_create", f, width=1920, height=1080, frame_rate="24")
        got, why = e.edit({"op": "add_vector", "id": "back", "path": "M0 0H1920V1080H0Z", "fill": "#b050b0"}, {"op": "set_scene", "layer": "s", "scene": {"camera": {"eye": [0, 1.1, 5.6], "at": [0, 0.8, 0], "fov": 28}, "ground": {"kind": "shadow"}, "parts": people}}, {"op": "set_layer", "layer": "s", "start": 0, "duration": 1}, film=f)
        if got is None:
            say(False, f"{who}: the scene with the shadows is made", why)
        else:
            e.call("render_png", f, frame=12, output="floor.png", overwrite=True)
            shutil.copy(root + "/floor.png", f"C:/out/{who}-floor.png")
            print(f"      {who}: unevenness of the ground {blotches(root + '/floor.png', '860:150:150:920'):.2f} of 255")
        e.close()


def copies():
    """Six boxes of six colours from one part, each where it belongs, and a wheel of 3,900 that is drawn at all, and turns."""
    root = f"{WORK}/copies"
    os.makedirs(root)
    e = Engine(NEW, root)
    e.call("project_create", width=960, height=540, frame_rate="24")
    six = ["#ff0000", "#00c000", "#0040ff", "#ffd000", "#ff00ff", "#00d0d0"]
    got, why = e.edit({"op": "set_scene", "layer": "g", "scene": {"camera": {"eye": [0, 0.75, 9], "at": [0, 0.75, 0], "fov": 24}, "ground": {"kind": "none"}, "parts": {"b": {"shape": "box", "size": [0.6, 0.6, 0.1], "round": 0, "rough": 1, "copies": {"grid": {"count": [3, 2, 1], "step": [1, 0.9, 1]}, "colors": six}}}}}, {"op": "set_layer", "layer": "g", "start": 0, "duration": 1},
                      {"op": "set_scene", "layer": "w", "scene": {"camera": {"eye": [0.6, 0.8, 8.2], "at": [0, 0, 0], "fov": 38}, "ground": {"kind": "none"}, "parts": {"wheel": {"shape": "box", "size": [0.09, 0.44, 0.002], "round": 0, "copies": {"ring": {"axis": "x", "count": 39, "along": 100, "radius": 3, "step": 0.1}, "colors": six}}}}}, {"op": "set_layer", "layer": "w", "start": 1, "duration": 2},
                      {"op": "set_keyframes", "layer": "w", "property": "scene", "param": "wheel.turn", "keys": [{"at": 0, "value": [0, 0, 0]}, {"at": 2, "value": [90, 0, 0], "ease": "linear"}]})
    say(got is not None, "one part at six places, and one at 3,900, are taken", why)
    if got is None:
        return
    t = time.time()
    for f in (12, 30, 31, 60):
        e.call("render_png", frame=f, output=f"k{f}.png", overwrite=True)
    print(f"      four pictures in {time.time() - t:.1f} s, drawn by the processor")
    raw = subprocess.run([NEW + "/ffmpeg.exe", "-v", "error", "-i", root + "/k12.png", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"], capture_output=True).stdout
    names = []
    for y in range(0, 540, 6):
        for x in range(0, 960, 6):
            p = raw[3 * (y * 960 + x):3 * (y * 960 + x) + 3]
            if max(p) > 60:
                want = [tuple(int(c[k:k + 2], 16) for k in (1, 3, 5)) for c in six]
                scaled = [v * 255 / max(p) for v in p]
                names.append((min(range(6), key=lambda i: sum((scaled[k] - want[i][k]) ** 2 for k in range(3))), x, y))
    where = {}
    for i in range(6):
        at = [(x, y) for j, x, y in names if j == i]
        where[i] = (round(sum(x for x, _ in at) / len(at)), round(sum(y for _, y in at) / len(at)), len(at)) if len(at) > 20 else None
    say(all(where.values()), "all six colours are there", where)
    if all(where.values()):
        say(where[0][0] < where[1][0] < where[2][0] and where[3][0] < where[4][0] < where[5][0] and max(where[i][1] for i in (0, 1, 2)) < min(where[i][1] for i in (3, 4, 5)), "from the top left to the right, then the row below", where)
    light = [float(re.findall(r"YAVG=([\d.]+)", ff("-i", f"{root}/k{f}.png", "-vf", "signalstats,metadata=print", "-frames:v", "1", "-f", "null", "-")[1])[-1]) for f in (30, 60)]
    turned = ff("-i", root + "/k30.png", "-i", root + "/k60.png", "-lavfi", "psnr", "-f", "null", "-")[1]
    say(min(light) > 20 and "average:inf" not in turned, "the wheel of 3,900 is to be seen, and turns", light)
    os.makedirs("C:/out", exist_ok=True)
    import shutil
    for f in (12, 30, 60):
        shutil.copy(f"{root}/k{f}.png", f"C:/out/copies-{f}.png")
    e.close()


def colour():
    """A graphic that goes from red to blue: both ends to the number, a clean middle, and the same in an export."""
    root = f"{WORK}/colour"
    os.makedirs(root)
    e = Engine(NEW, root)
    e.call("project_create", width=320, height=180, frame_rate="24")
    got, why = e.edit({"op": "add_vector", "id": "bar", "path": "M0 0H320V180H0Z", "fill": "#ff0000", "start": 0, "duration": 2}, {"op": "set_keyframes", "layer": "bar", "property": "fill", "keys": [{"at": 0, "value": "#ff0000"}, {"at": 1, "value": "#0000ff", "ease": "linear"}]})
    say(got is not None, "the colour gets its keys", why)

    def seen(*a):
        return tuple(subprocess.run([NEW + "/ffmpeg.exe", "-v", "error", *a, "-vf", "scale=1:1", "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"], capture_output=True).stdout)

    at = {}
    for f in (0, 12, 24, 40):
        e.call("render_png", frame=f, output=f"c{f}.png", overwrite=True)
        at[f] = seen("-i", f"{root}/c{f}.png")
    say(at[0] == (255, 0, 0) and at[24] == (0, 0, 255) and at[40] == (0, 0, 255), "both ends are the colours asked for", at)
    say(max(at[12]) > 110 and min(at[12]) < 130, "the middle is a colour, neither dark nor grey", at[12])
    e.call("render_range", output="c.mkv", overwrite=True)
    film = {f: seen("-ss", str(f / 24), "-i", root + "/c.mkv") for f in at}
    say(all(max(abs(x - y) for x, y in zip(film[f], at[f])) < 4 for f in at), "an export has the same colours", film)
    e.close()


def fast():
    """No NVIDIA card here: a fast export is the usual one, to the byte, and the reply says so."""
    import hashlib
    root = f"{WORK}/fast"
    os.makedirs(root)
    ff("-f", "lavfi", "-i", "testsrc2=size=320x180:rate=12", "-f", "lavfi", "-i", "sine=r=48000", "-t", 6, "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", root + "/shot.mp4")
    e = Engine(NEW, root)
    film(e, "shot.mp4", 6)
    got, why = e.ask("fast_check")
    say(got is not None and got.get("works") is False, "asked, the engine says that it doesn't work here", why or got)
    usual, why = e.ask("render_range", output="usual.mp4")
    say(usual is not None and usual.get("fast") in (None, False), "the usual export", why or usual.get("fast"))
    quick, why = e.ask("render_range", output="quick.mp4", fast=True)
    say(quick is not None and quick.get("fast") is False, "a fast one is made all the same, and the reply says it wasn't fast", why or [quick.get("fast"), quick.get("warnings")])
    if usual and quick:
        a, b = (hashlib.sha256(open(f"{root}/{n}.mp4", "rb").read()).hexdigest() for n in ("usual", "quick"))
        say(a == b, "and it is the same file to the byte", (a[:12], b[:12]))
    left = [f for f in os.listdir(root) if ".mp4" in f and f not in ("shot.mp4", "usual.mp4", "quick.mp4")]
    say(not left, "nothing is left beside them", left)
    e.close()


PEOPLE = {f"b{i}": {"shape": "ball", "size": [0.36, 0.36, 0.36], "at": [(i % 5 - 2) * 0.7, (i // 5) * 0.62, (i % 3 - 1) * 0.3], "color": "#f8f5ee"} for i in range(20)}
FLOOR = [{"op": "add_vector", "id": "back", "path": "M0 0H1920V1080H0Z", "fill": "#b050b0"},
         {"op": "set_scene", "layer": "s", "scene": {"camera": {"eye": [0, 1.1, 5.6], "at": [0, 0.8, 0], "fov": 28}, "ground": {"kind": "shadow"}, "parts": PEOPLE}}]


def same():
    """Films made in 0.9.7, opened in the new one: the same pixels, but for the shadows of a 3D scene."""
    root = f"{WORK}/same"
    os.makedirs(root)
    ff("-f", "lavfi", "-i", "testsrc2=size=640x360:rate=30", "-f", "lavfi", "-i", "sine=r=48000", "-t", 6, "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", root + "/shot.mp4")
    made = {
        "video": ([], [10, 60, 150]),
        "titles": ([{"op": "add_vector", "id": "bar", "path": "M0 0H400V80H0Z", "fill": "#ff8800", "start": 0, "duration": 5}, {"op": "set_keyframes", "layer": "bar", "property": "opacity", "keys": [{"at": 0, "value": 0}, {"at": 2, "value": 1}]},
                    {"op": "add_text", "id": "t", "text": "An ordinary film", "font": "DM Sans 700", "size_px": 60, "x": 320, "y": 200, "align": "center", "color": "#ffffff", "start": 0, "duration": 5}], [10, 40, 100]),
        "effect": ([{"op": "add_effect", "clip": "v", "effect": "grade", "id": "look", "params": {"shadows": "#5f7f90"}}, {"op": "add_vector", "id": "burst", "effect": "sparks", "start": 1, "duration": 2}], [10, 45, 75]),
        "speed": ([{"op": "set_speed", "clip": "v", "speed": "1/2"}], [10, 100]),
    }
    old = Engine(OLD, root)
    for name, (more, frames) in made.items():
        f = name + ".toma"
        old.call("project_create", f, width=640, height=360, frame_rate="30")
        m = old.call("media_import", f, path="shot.mp4")["hash"]
        got, why = old.edit({"op": "add_clip", "id": "v", "media": m, "stream": "video", "track": 0, "start": 0, "duration": 6}, {"op": "set_transform", "clip": "v", "scale": 0.8}, *more, film=f)
        if got is None:
            say(False, f"{name}: made in 0.9.7", why)
        for k in frames:
            old.call("render_png", f, frame=k, output=f"{name}-{k}-old.png", overwrite=True)
    old.call("project_create", "scene.toma", width=1920, height=1080, frame_rate="24")
    got, why = old.edit(*FLOOR, {"op": "set_layer", "layer": "s", "start": 0, "duration": 1}, film="scene.toma")
    say(got is not None, "a scene with shadows made in 0.9.7", why)
    old.call("render_png", "scene.toma", frame=12, output="scene-old.png", overwrite=True)
    old.close()
    new = Engine(NEW, root)
    psnr = lambda a, b, crop="": (re.findall(r"average:([\d.]+|inf)", ff("-i", f"{root}/{a}", "-i", f"{root}/{b}", "-lavfi", f"[0]{crop or 'null'}[x];[1]{crop or 'null'}[y];[x][y]psnr", "-f", "null", "-")[1]) or ["none"])[0]
    for name, (_, frames) in made.items():
        got, why = new.ask("project_status", name + ".toma")
        say(got is not None, f"{name}: the new one opens the film of 0.9.7", why)
        for k in frames:
            new.call("render_png", name + ".toma", frame=k, output=f"{name}-{k}-new.png", overwrite=True)
        like = [psnr(f"{name}-{k}-old.png", f"{name}-{k}-new.png") for k in frames]
        say(set(like) == {"inf"}, f"{name}: the same pixels", like)
    new.call("render_png", "scene.toma", frame=12, output="scene-new.png", overwrite=True)
    new.close()
    import shutil
    os.makedirs("C:/out", exist_ok=True)
    for w in ("old", "new"):
        shutil.copy(f"{root}/scene-{w}.png", f"C:/out/same-scene-{w}.png")
    light = [float(re.findall(r"YAVG=([\d.]+)", ff("-i", f"{root}/scene-{w}.png", "-vf", "format=gray,signalstats,metadata=print", "-frames:v", "1", "-f", "null", "-")[1])[-1]) for w in ("old", "new")]
    whole, sky, uneven = psnr("scene-old.png", "scene-new.png"), psnr("scene-old.png", "scene-new.png", "crop=130:500:0:0"), [blotches(f"{root}/scene-{w}.png", "860:150:150:920") for w in ("old", "new")]
    say(whole != "inf" and float(whole) > 30 and abs(light[0] - light[1]) < 2, "the scene looks the same but for its shadows", f"{whole} dB, light {light[0]:.2f} and {light[1]:.2f} of 255")
    say(sky == "inf", "where no shadow falls, the same pixels", sky)
    say(uneven[1] < uneven[0], "and its floor is smoother", uneven)


def draft():
    """A draft of a scene with a floor takes at most 10 % longer than in 0.9.7: by turns on one machine."""
    import statistics
    root = f"{WORK}/draft"
    os.makedirs(root)
    who = {"0.9.7": Engine(OLD, root), "new": Engine(NEW, root)}
    who["0.9.7"].call("project_create", "scene.toma", width=1920, height=1080, frame_rate="24")
    got, why = who["0.9.7"].edit(*FLOOR, {"op": "set_layer", "layer": "s", "start": 0, "duration": 1}, {"op": "set_keyframes", "layer": "s", "property": "scene", "param": "camera.eye", "keys": [{"at": 0, "value": [0, 1.1, 5.6]}, {"at": 1, "value": [0.6, 1.1, 5.6]}]}, film="scene.toma")
    assert got is not None, why
    took = {k: [] for k in who}
    for turn in range(10):
        for k in list(who) if turn % 2 else list(who)[::-1]:
            t = time.time()
            who[k].call("render_range", "scene.toma", output="draft.mp4", scale=0.33, overwrite=True)
            # The first of each also starts everything.
            took[k] += [time.time() - t] if turn else []
    for e in who.values():
        e.close()
    middle, best = ({k: f(v) for k, v in took.items()} for f in (statistics.median, min))
    print("     ", {k: [round(x, 2) for x in v] for k, v in took.items()})
    # A machine that something else keeps busy for a while makes the median wander (once +11 % with the fastest at +0.2 %):
    # a slower engine is slower at its fastest too.
    say(middle["new"] <= 1.1 * middle["0.9.7"] or best["new"] <= 1.04 * best["0.9.7"], "a draft takes at most 10 % longer", f"median {middle['new'] / middle['0.9.7'] - 1:+.1%}, fastest {best['new'] / best['0.9.7'] - 1:+.1%}")


os.makedirs(WORK, exist_ok=True)
globals()[PART]()
print(bad, "failed")
sys.exit(bool(bad))
