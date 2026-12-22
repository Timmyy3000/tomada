#!/usr/bin/env python3
"""The same scenes in Tomada, Remotion, HyperFrames and FFmpeg, timed.

    python3 scripts/race.py prepare --work out/race --server target/release/tomada-mcp --tools out/tools
    python3 scripts/race.py time    ... [--scenes cut,words] [--in tomada,ffmpeg] [--runs 5]
    python3 scripts/race.py memory  ...     one more render each, with memory sampled
    python3 scripts/race.py quality ...     each result against a lossless render of its own
    python3 scripts/race.py table   ...     the results so far

`--tools` holds `remotion` and `hyperframes`, each a folder with the package
installed by npm. Needs ffmpeg with libass and NVENC on PATH, and psutil and
fonttools. Everything made goes under `--work`; results.jsonl there takes one
line per measurement. `--lock FILE` is kept in place while anything is timed.

What is timed, from starting the process to the finished file:
  cold    nothing kept from before: no frame cache, no bundle. The project, page
          or component is written and its media is there.
  again   the same render once more, with what the tool keeps between renders
  edit    one word changed, then rendered (scenes with words)
  still   one full-size frame as a PNG; `still_warm` where the tool can stay open
"""
import argparse, contextlib, json, os, pathlib, re, shutil, statistics, subprocess, sys, threading, time

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import race_scenes as S
from engine_smoke import Engine

TOOLS = ["tomada", "ffmpeg", "remotion", "hyperframes"]
WORDED = {"words", "layers", "masked"}
CHANGED = ["plot", "tale", "yarn", "epic", "saga"]


class Race:
    def __init__(self, args):
        self.work, self.tools = args.work.resolve(), args.tools.resolve()
        self.server, self.args = args.server.resolve(), args
        self.media = self.work / "media"
        tmp = self.work / "tmp"
        tmp.mkdir(parents=True, exist_ok=True)
        self.env = {**os.environ, "TEMP": str(tmp), "TMP": str(tmp), "HYPERFRAMES_NO_TELEMETRY": "1", "DO_NOT_TRACK": "1"}
        self.env.update(json.loads(args.env))

    # One command, timed. Its output goes to a log that is shown if it fails.
    def go(self, command, cwd):
        log = self.work / "last.log"
        with open(log, "wb") as out:
            began = time.perf_counter()
            code = subprocess.run([str(c) for c in command], cwd=cwd, env=self.env, stdout=out, stderr=out, timeout=self.args.limit).returncode
            took = time.perf_counter() - began
        if code:
            raise RuntimeError(f"exit {code}: {' '.join(str(c) for c in command)[:300]}\n{log.read_text(errors='replace')[-1500:]}")
        return took

    def out(self, tool, scene, kind="mp4"):
        folder = self.work / "out"
        folder.mkdir(exist_ok=True)
        return folder / f"{scene}-{tool}.{kind}"

    # ---- Tomada: a server that stays, as a client keeps it
    def engine(self, cold=False):
        root = self.work / "tomada"
        if cold:
            shutil.rmtree(root / ".tomada-cache", ignore_errors=True)
        return Engine(self.server, root)

    def tomada_render(self, engine, scene, kind="mp4", **more):
        engine.call("render_range", project=f"{scene}.toma", output=f"{scene}.{kind}", overwrite=True, **more)
        return self.work / "tomada" / f"{scene}.{kind}"

    def tomada(self, scene, runs):
        for run in range(runs):
            began = time.perf_counter()
            engine = self.engine(cold=True)
            made = self.tomada_render(engine, scene)
            yield "cold", time.perf_counter() - began
            began = time.perf_counter()
            self.tomada_render(engine, scene)
            yield "again", time.perf_counter() - began
            shutil.copy(made, self.out("tomada", scene))
            if scene in WORDED:
                began = time.perf_counter()
                S.tomada(scene, engine, f"{scene}.toma", "media", change=f"{CHANGED[run % 5]}{time.time_ns() % 1000}" if scene == "words" else f"{time.time_ns() % 1000:03d}" if scene == "layers" else f"WORD{time.time_ns() % 100:02d}")
                self.tomada_render(engine, scene)
                yield "edit", time.perf_counter() - began
                head = engine.call("project_status", project=f"{scene}.toma")["revision"]
                engine.call("edit_undo", project=f"{scene}.toma", expected_revision=head)
            began = time.perf_counter()
            engine.call("render_png", project=f"{scene}.toma", output="still.png", frame=S.STILL[scene] - run - 1, clean=True, overwrite=True)
            yield "still_warm", time.perf_counter() - began
            engine.close()
            began = time.perf_counter()
            engine = self.engine(cold=True)
            engine.call("render_png", project=f"{scene}.toma", output="still.png", frame=S.STILL[scene], overwrite=True)
            yield "still", time.perf_counter() - began
            engine.close()
            shutil.copy(self.work / "tomada" / "still.png", self.out("tomada", scene, "png"))

    # ---- FFmpeg: NVENC, filters on all threads
    def ffmpeg_command(self, scene, output, change=None, codec=None):
        inputs, graph = S.ffmpeg(scene, self.work / "ffmpeg", change)
        bits = self.args.rates.get(scene, 12_000_000)
        codec = codec or ["-c:v", "h264_nvenc", "-preset", "p4", "-rc", "vbr", "-b:v", bits, "-maxrate", bits * 2, "-bufsize", bits * 2]
        return ["ffmpeg", "-v", "error", "-y", *inputs, "-filter_complex", graph + ";[v]scale=out_color_matrix=bt709:out_range=tv,format=yuv420p[o]", "-map", "[o]", "-t", S.SECONDS, *codec, "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", output]

    def ffmpeg(self, scene, runs):
        folder = self.work / "ffmpeg"
        for run in range(runs):
            command = self.ffmpeg_command(scene, self.out("ffmpeg", scene))
            yield "cold", self.go(command, folder)
            yield "again", self.go(command, folder)
            if scene in WORDED:
                yield "edit", self.go(self.ffmpeg_command(scene, self.work / "edit.mp4", CHANGED[run % 5]), folder)
            inputs, graph = S.ffmpeg(scene, folder)
            pick = f";[v]select=eq(n\\,{S.STILL[scene]})[o]"
            yield "still", self.go(["ffmpeg", "-v", "error", "-y", *inputs, "-filter_complex", graph + pick, "-map", "[o]", "-frames:v", 1, self.out("ffmpeg", scene, "png")], folder)

    # ---- Remotion
    def remotion_cli(self, *command):
        return ["node", self.tools / "remotion" / "node_modules" / "@remotion" / "cli" / "remotion-cli.js", *command, "--log=error"]

    def remotion_flags(self, scene):
        return ["--muted", "--codec=h264", "--pixel-format=yuv420p", "--color-space=bt709", f"--concurrency={self.args.concurrency}", f"--gl={self.args.gl}", "--jpeg-quality=90",
                "--hardware-acceleration=required", f"--video-bitrate={self.args.rates.get(scene, 12_000_000) // 1000}K"]

    def remotion_bundle(self):
        project = self.tools / "remotion"
        return self.go(self.remotion_cli("bundle", "src/index.jsx", "--out-dir=build", "--public-dir=public"), project)

    def remotion(self, scene, runs):
        project = self.tools / "remotion"
        render = lambda output, *more: self.remotion_cli("render", "build", scene, output, *self.remotion_flags(scene), *more)
        for run in range(runs):
            shutil.rmtree(project / "build", ignore_errors=True)
            shutil.rmtree(project / "node_modules" / ".cache", ignore_errors=True)
            yield "cold", self.remotion_bundle() + self.go(render(self.out("remotion", scene)), project)
            yield "again", self.go(render(self.out("remotion", scene)), project)
            if scene in WORDED:
                props = self.work / "props.json"
                props.write_text(json.dumps({"word": CHANGED[run % 5]}))
                yield "edit", self.go(render(self.work / "edit.mp4", f"--props={props}"), project)
            yield "still", self.go(self.remotion_cli("still", "build", scene, self.out("remotion", scene, "png"), f"--frame={S.STILL[scene]}", f"--gl={self.args.gl}"), project)

    # ---- HyperFrames
    def hyperframes_cli(self, *command):
        return ["node", self.tools / "hyperframes" / "node_modules" / "hyperframes" / "dist" / "cli.js", *command]

    def hyperframes_flags(self, scene):
        return ["-f", S.FPS, "--browser-gpu", "--gpu", "--video-bitrate", f"{self.args.rates.get(scene, 12_000_000) // 1000}k", "-w", self.args.workers, "--quiet", "--frames-cache-dir", self.work / "hf-cache"]

    def hyperframes(self, scene, runs):
        project = self.work / "hyperframes" / scene
        render = lambda output: self.hyperframes_cli("render", ".", "-o", output, *self.hyperframes_flags(scene))
        for run in range(runs):
            shutil.rmtree(self.work / "hf-cache", ignore_errors=True)
            yield "cold", self.go(render(self.out("hyperframes", scene)), project)
            yield "again", self.go(render(self.out("hyperframes", scene)), project)
            if scene in WORDED:
                S.hyperframes(scene, project, self.media, CHANGED[run % 5])
                yield "edit", self.go(render(self.work / "edit.mp4"), project)
                S.hyperframes(scene, project, self.media)
            stills = self.work / "hf-still"
            yield "still", self.go(self.hyperframes_cli("snapshot", ".", "--at", f"{S.STILL[scene] / S.FPS:.4f}", "--no-end", "-o", stills, "--browser-gpu"), project)
            for png in sorted(stills.glob("*.png"))[:1]:
                shutil.copy(png, self.out("hyperframes", scene, "png"))

    # ---- Everything made once
    def prepare(self):
        S.make_media(self.media)
        shutil.copy(S.FONT, self.media / "font.otf")
        for i, color in enumerate(S.COLORS):
            (self.media / f"card{i}.svg").write_text(f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 72 48"><path d="{S.CARD}" fill="{color}"/></svg>')
        gsap = self.tools / "hyperframes" / "node_modules" / "gsap" / "dist" / "gsap.min.js"

        def share(folder, *names):
            folder.mkdir(parents=True, exist_ok=True)
            for name in names:
                (folder / name).unlink(missing_ok=True)
                os.link(self.media / name, folder / name)
        root = self.work / "tomada"
        share(root / "media", *(p.name for p in self.media.iterdir() if p.suffix in (".mp4", ".svg", ".otf")))
        for scene in S.SCENES:
            (root / f"{scene}.toma").unlink(missing_ok=True)
        engine = Engine(self.server, root)
        for scene in S.SCENES:
            S.tomada(scene, engine, f"{scene}.toma", "media")
        # FFmpeg draws no SVG: it gets the page as a picture, as large as the push needs.
        if not (self.media / "page.png").exists():
            (root / "page-still.toma").unlink(missing_ok=True)
            engine.call("project_create", project="page-still.toma", width=round(S.W * S.ZOOM), height=round(S.H * S.ZOOM))
            svg = engine.call("asset_import", project="page-still.toma", path="media/page.svg", kind="svg")["hash"]
            engine.call("edit_apply", project="page-still.toma", expected_revision=0, ops=[{"op": "add_vector", "id": "page", "svg": svg, "x": 0, "y": 0, "scale": S.ZOOM}])
            engine.call("render_png", project="page-still.toma", output="page.png", overwrite=True)
            shutil.copy(root / "page.png", self.media / "page.png")
        engine.close()
        share(self.work / "ffmpeg" / "media", "a.mp4", "b.mp4", "matte.mp4", "page.png", "font.otf")
        share(self.tools / "remotion" / "public", "a.mp4", "b.mp4", "person.webm", "page.svg", "font.otf")
        S.remotion(self.tools / "remotion")
        for scene in S.SCENES:
            project = self.work / "hyperframes" / scene
            share(project / "media", *{"cut": ["a.mp4", "b.mp4", "font.otf"], "masked": ["a.mp4", "person.webm", "font.otf"], "words": ["a.mp4", "font.otf"], "glow": ["a.mp4", "font.otf"]}.get(scene, ["font.otf"]))
            shutil.copy(gsap, project / "gsap.min.js")
            S.hyperframes(scene, project, self.media)


# ---- Measuring ----------------------------------------------------------------

def gpu(query):
    try:
        out = subprocess.run(["nvidia-smi", f"--query-gpu={query}", "--format=csv,noheader,nounits"], capture_output=True, text=True, timeout=20).stdout
        return [float(v) for v in out.strip().split(",")]
    except (OSError, ValueError, subprocess.TimeoutExpired):
        return None


def load():
    """Over three seconds: the processor's mean load and the card's highest."""
    import psutil
    psutil.cpu_percent()
    card = []
    for _ in range(6):
        time.sleep(0.4)
        card.append((gpu("utilization.gpu") or [0])[0])
    return {"cpu_percent": psutil.cpu_percent(), "gpu_percent": max(card)}


@contextlib.contextmanager
def lock(file):
    if file:
        file.write_text(f"race.py {os.getpid()} {time.strftime('%H:%M:%S')}\n")
    try:
        yield
    finally:
        if file:
            file.unlink(missing_ok=True)


class Memory:
    """The most this process's children hold together, and the most graphics memory in use beyond what was at the start."""
    def __init__(self, every=0.1):
        self.every = every

    def __enter__(self):
        self.stop, self.ram, self.base, self.vram = False, 0, (gpu("memory.used") or [0])[0], 0
        self.thread = threading.Thread(target=self.watch)
        self.thread.start()
        return self

    def watch(self):
        import psutil
        me = psutil.Process()
        while not self.stop:
            total = 0
            for p in me.children(recursive=True):
                with contextlib.suppress(psutil.Error):
                    total += p.memory_info().private if os.name == "nt" else p.memory_info().rss
            self.ram = max(self.ram, total)
            self.vram = max(self.vram, (gpu("memory.used") or [0])[0] - self.base)
            time.sleep(self.every)

    def __exit__(self, *_):
        self.stop = True
        self.thread.join()


def probe(file):
    out = subprocess.run(["ffprobe", "-v", "error", "-select_streams", "v:0", "-count_packets", "-show_entries", "stream=codec_name,profile,width,height,pix_fmt,r_frame_rate,nb_read_packets,bit_rate,color_space", "-of", "json", str(file)], capture_output=True, text=True, timeout=60).stdout
    return json.loads(out)["streams"][0]


def score(file, truth, size=(S.W, S.H)):
    """SSIM and VMAF of `file` against `truth`, both read by their own colour tags; untagged is BT.601, FFmpeg's default when it makes YUV of RGB."""
    def matrix(f):
        p = probe(f)
        if p["pix_fmt"].startswith(("bgr", "gbr", "rgb")):
            return "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p"
        return f"scale=in_color_matrix={'bt709' if p.get('color_space') == 'bt709' else 'bt601'}:out_color_matrix=bt709:out_range=tv,format=yuv420p"
    graph = f"[0]{matrix(file)},settb=1/30,setpts=N,split[a][b];[1]{matrix(truth)},settb=1/30,setpts=N,split[c][d];[a][c]ssim[x];[b][d]libvmaf=n_threads=12:n_subsample=3[y]"
    err = subprocess.run(["ffmpeg", "-hide_banner", "-i", str(file), "-i", str(truth), "-filter_complex", graph, "-map", "[x]", "-f", "null", "-", "-map", "[y]", "-f", "null", "-"], capture_output=True, text=True, timeout=600).stderr
    ssim, vmaf = re.search(r"SSIM.*All:([\d.]+)", err), re.search(r"VMAF score: ([\d.]+)", err)
    if not ssim or not vmaf:
        raise RuntimeError(err[-1500:])
    return {"ssim": float(ssim[1]), "vmaf": float(vmaf[1])}


def lossless(race, tool, scene):
    """The scene once more, without loss, by the same tool."""
    out = race.out(tool + "-lossless", scene, "mkv" if tool in ("tomada", "ffmpeg") else "mp4")
    if out.exists():
        return out
    if tool == "tomada":
        engine = race.engine()
        shutil.move(race.tomada_render(engine, scene, "mkv"), out)
        engine.close()
    elif tool == "ffmpeg":
        race.go(race.ffmpeg_command(scene, out, codec=["-c:v", "ffv1"]), race.work / "ffmpeg")
    elif tool == "remotion":
        flags = [f for f in race.remotion_flags(scene) if not f.startswith(("--hardware", "--video-bitrate", "--jpeg", "--pixel"))]
        race.go(race.remotion_cli("render", "build", scene, out, *flags, "--image-format=png", "--crf=1", "--pixel-format=yuv444p"), race.tools / "remotion")
    else:
        race.go(race.hyperframes_cli("render", ".", "-o", out, "-f", S.FPS, "--browser-gpu", "--crf", 0, "--chroma-subsampling", "444", "--video-frame-format", "png", "--quiet", "--frames-cache-dir", race.work / "hf-cache"), race.work / "hyperframes" / scene)
    return out


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("what", choices=["prepare", "time", "memory", "quality", "table"])
    ap.add_argument("--work", required=True, type=pathlib.Path)
    ap.add_argument("--server", required=True, type=pathlib.Path)
    ap.add_argument("--tools", required=True, type=pathlib.Path)
    ap.add_argument("--scenes", default=",".join(S.SCENES))
    ap.add_argument("--in", dest="runners", default=",".join(TOOLS))
    ap.add_argument("--runs", type=int, default=5)
    ap.add_argument("--limit", type=float, default=300, help="seconds one command may take")
    ap.add_argument("--lock", type=pathlib.Path)
    ap.add_argument("--busy", type=float, default=20, help="refuse to time above this load of the processor or the card, in percent")
    ap.add_argument("--memory", action="store_true", help="sample memory once a second during the first cold render, for tools too slow to render again for it")
    ap.add_argument("--concurrency", default="8", help="Remotion's")
    ap.add_argument("--workers", default="auto", help="HyperFrames'")
    ap.add_argument("--gl", default="angle", help="Remotion's")
    ap.add_argument("--rates", type=json.loads, default={}, help='bits per second for the hardware encoders, as {"cut": 9000000}')
    ap.add_argument("--env", default="{}", help="more environment for the tools, as JSON")
    ap.add_argument("--note", default="")
    args = ap.parse_args()
    race = Race(args)
    results = args.work / "results.jsonl"

    def record(**line):
        line = {"at": time.strftime("%Y-%m-%d %H:%M:%S"), "note": args.note, **line}
        with open(results, "a") as f:
            f.write(json.dumps(line) + "\n")
        print(json.dumps(line), flush=True)
    if args.what == "prepare":
        return race.prepare()
    if args.what == "table":
        return table(results, args.note)
    for scene in args.scenes.split(","):
        for tool in args.runners.split(","):
            try:
                if args.what == "time":
                    before = load()
                    if max(before.values()) > args.busy:
                        sys.exit(f"busy: {before}")
                    with lock(args.lock):
                        runs = getattr(race, tool)(scene, args.runs)
                        if args.memory:
                            with Memory(1) as m:
                                kind, seconds = next(runs)
                            record(scene=scene, tool=tool, kind=kind, seconds=round(seconds, 4), load=before)
                            record(scene=scene, tool=tool, kind="memory", ram_mb=round(m.ram / 1e6), vram_mb=round(m.vram))
                        for kind, seconds in runs:
                            record(scene=scene, tool=tool, kind=kind, seconds=round(seconds, 4), load=before)
                elif args.what == "memory":
                    with lock(args.lock), Memory() as m:
                        next(getattr(race, tool)(scene, 1))
                    record(scene=scene, tool=tool, kind="memory", ram_mb=round(m.ram / 1e6), vram_mb=round(m.vram))
                else:
                    made = race.out(tool, scene)
                    truth = lossless(race, tool, scene)
                    shape = probe(made)
                    record(scene=scene, tool=tool, kind="quality", mbps=round(made.stat().st_size * 8 / S.SECONDS / 1e6, 2), frames=int(shape["nb_read_packets"]), shape=f"{shape['codec_name']} {shape['width']}x{shape['height']} {shape['r_frame_rate']} {shape['pix_fmt']}", own=score(made, truth), like_tomada=None if tool == "tomada" else score(truth, lossless(race, "tomada", scene)))
            except (RuntimeError, subprocess.TimeoutExpired) as e:
                record(scene=scene, tool=tool, kind="failed", why=str(e)[-1200:])


def table(results, note):
    lines = [json.loads(l) for l in open(results)]
    lines = [l for l in lines if l["note"] == note]
    for scene in S.SCENES:
        print(f"\n{scene}")
        for tool in TOOLS:
            mine = [l for l in lines if (l["scene"], l["tool"]) == (scene, tool)]
            cells = []
            for kind in ["cold", "again", "edit", "still", "still_warm"]:
                t = [l["seconds"] for l in mine if l["kind"] == kind]
                if t:
                    cells.append(f"{kind} {statistics.median(t):.2f} ({min(t):.2f}-{max(t):.2f}, n={len(t)})")
            cells += [f"ram {l['ram_mb']} vram {l['vram_mb']}" for l in mine if l["kind"] == "memory"][-1:]
            cells += [f"{l['mbps']} Mbps ssim {l['own']['ssim']:.4f} vmaf {l['own']['vmaf']:.1f} like {l['like_tomada'] and l['like_tomada']['ssim']}" for l in mine if l["kind"] == "quality"][-1:]
            print(f"  {tool:12}", " | ".join(cells))


if __name__ == "__main__":
    main()
