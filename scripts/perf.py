#!/usr/bin/env python3
"""Speed of the engine as a client meets it: one tomada-mcp process on stdio,
synthetic media, numbers in milliseconds.

    python3 scripts/perf.py --server target/release/tomada-mcp --work out/perf
    python3 scripts/perf.py --server target/release/tomada-mcp --work out/perf --check --machine vps
    py scripts\\perf.py --server target\\release\\tomada-mcp.exe --work out\\perf --machine windows-reference --update

Standard library only. FFmpeg must be on PATH or named by TOMADA_FFMPEG.
`--work` keeps the generated media between runs (making it is the slow
part); everything else in it is made again each time.

Every path is measured `--runs` times (default 5) and the median is
reported. A path whose name ends in `_p95` takes the 95th percentile of
many calls in each run, then the median of those. Lower is better for
every number.

    --long      also make and measure a one-hour 1080p file (minutes to make)
    --check     compare with perf/baseline.json for --machine and exit 1 when
                a path is over its budget, or more than 10% (and more than
                2 ms) slower than the baseline. A path listed under
                "waived" with a reason may be over its budget; it still
                fails when it is slower than its baseline.
    --update    write this run's numbers into the baseline for --machine
    --only A,B  measure only the groups named: imports, seek, agent, render, live, pcm,
                and the opt-in peaks

    --timing-log FILE  enable TOMADA_TIMING and append engine stderr for diagnostic runs
    Additional opt-in groups: preview1080
    (direct spawn and repeat, composite repeat under preview_warm_1080p_ms),
    export10 (transformed 10 s MP4, cold/repeat/clean/audio edit/picture edit/edited clean).
    Run these separately from baseline gating when collecting diagnostics.

What it measures:

  imports   media_import of one 10 s 1080p clip, of the long file, and of
            twenty 2 s clips one after another and all sent at once; and
            the twenty in one media_import_many
  seek      render_png of a frame at the start, middle and end of the long
            file from a server that has decoded nothing, the next frame
            after each, a jump across the file in a running server, the
            same frame again, and the same frame again of a 29.97 fps file
            that is shown as it is
  agent     on a 200-clip project: project_status, timeline_inspect,
            history_list, edit_apply, edit_undo, edit_redo, how long a new
            server takes to answer project_status, and how big that answer is
  render    five seconds of 1080p to an MP4, per second of video: one
            shot full frame, the shot placed with a transform, and the shot
            with a translucent inset of itself above it
  live      two servers on one 200-clip project: how long after one has
            committed the other, which watches, has the notification; a
            timeline_diff one revision apart; and the processor time the
            watching server uses while quiet, as a percentage of one core:
            over five seconds, or forty on Windows, which counts processor
            time in 15.625 ms ticks (not measured where the system gives no
            way to)
  pcm       render_pcm_window, half a second of two overlapping clips with
            a fade, a clip level and a duck: with every source decoded for
            the call (a miss), and the 95th percentile of twenty windows at
            scattered places once the decoded sound is kept (hits); in a new
            server, audio_prewarm of three seconds and the first window
            after it; in a ten-minute AAC source, a window nine minutes in
            (started from a seek), the next piece read on from the decoder
            left there, the 99th percentile of twenty windows of kept sound
            each sent while a prewarm of fresh sound runs, and an edit_apply
            on a second server while the first starts a deep window
  speech    (opt-in) transcribe_track of a recorded speech clip given with
            --speech-clip (the bench uses a 114.9 s talking head), with the
            model named so it runs whatever memory is free; the speech
            models must be installed in TOMADA_MODELS (speech_model_install).
            The row is the whole call: loading the model and recognising.
  peaks     (opt-in) on an hour of 48 kHz stereo AAC speech-like sound
            with a pause every minute: the first media_peaks, which decodes
            it all; then, in a new server, a 2000-column outline of the hour
            and media_silences, both read from the cached levels
"""
import argparse, hashlib, json, os, pathlib, platform, shutil, statistics, subprocess, sys, time

HERE = pathlib.Path(__file__).resolve().parent
BASELINE = HERE.parent / "perf" / "baseline.json"
SLOWER = 1.10   # a path may be this much slower than its baseline
NOISE_MS = 2.0  # and a difference under this is not a regression
# How long the watching server is left quiet to measure its processor time.
# Windows counts a process's time in ticks of 15.625 ms: one tick in five
# seconds is already 0.31%, three times the 0.1% budget, so it waits longer there.
IDLE_SECONDS = 40 if os.name == "nt" else 5


class Engine:
    """One tomada-mcp process. One request at a time unless `burst` is used."""

    timing_log = None

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    def __init__(self, server, root, cache=True):
        args = [str(server), "--root", str(root)] + ([] if cache else ["--no-cache"])
        stderr = subprocess.DEVNULL
        if self.timing_log:
            stderr = self.timing_log.open("ab", buffering=0)
            stderr.write(f"\n--- {root.name} {server} cache={cache} ---\n".encode())
        try:
            self.proc = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=stderr,
                                         env=dict(os.environ, TOMADA_TIMING="1") if self.timing_log else None)
        finally:
            if self.timing_log:
                stderr.close()
        self.id = 0
        self.info = self.request("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "perf", "version": "0"}})["serverInfo"]
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def send(self, message):
        self.proc.stdin.write(json.dumps(message).encode("utf-8") + b"\n")
        self.proc.stdin.flush()

    def read(self):
        line = self.proc.stdout.readline()
        if not line:
            sys.exit(f"the server closed its output (exit code {self.proc.poll()})")
        return line

    def request(self, method, params):
        self.id += 1
        self.send({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params})
        reply = json.loads(self.read().decode("utf-8"))
        if reply.get("id") != self.id or "error" in reply:
            sys.exit(f"{method}: {reply}")
        return reply["result"]

    def call(self, tool, **arguments):
        result = self.request("tools/call", {"name": tool, "arguments": arguments})
        if result["isError"]:
            sys.exit(f"{tool} was refused: {json.dumps(result['structuredContent'])}")
        return result["structuredContent"]

    def timed(self, tool, **arguments):
        """(milliseconds, result) of one call."""
        start = time.perf_counter()
        result = self.call(tool, **arguments)
        return (time.perf_counter() - start) * 1000, result

    def raw(self, tool, **arguments):
        """The bytes of the reply line, as a client receives them."""
        self.id += 1
        self.send({"jsonrpc": "2.0", "id": self.id, "method": "tools/call", "params": {"name": tool, "arguments": arguments}})
        return self.read()

    def burst(self, calls):
        """Send every call before reading any reply. Milliseconds until the last reply."""
        start = time.perf_counter()
        for tool, arguments in calls:
            self.id += 1
            self.send({"jsonrpc": "2.0", "id": self.id, "method": "tools/call", "params": {"name": tool, "arguments": arguments}})
        for _ in calls:
            reply = json.loads(self.read().decode("utf-8"))
            if reply.get("result", {}).get("isError", True):
                sys.exit(f"a call in a burst failed: {reply}")
        return (time.perf_counter() - start) * 1000

    def close(self):
        self.proc.stdin.close()
        self.proc.wait(timeout=120)


def ffmpeg(*args):
    made = subprocess.run([os.environ.get("TOMADA_FFMPEG") or "ffmpeg", "-hide_banner", "-nostdin", "-v", "error", "-y", *args], capture_output=True, text=True)
    if made.returncode != 0:
        sys.exit(f"ffmpeg failed: {made.stderr.strip()}")


def video(path, size, rate, seconds, seed=0, source_rate=None):
    """An H.264 MP4 with AAC sound, a keyframe every two seconds."""
    if path.is_file():
        return
    print(f"making {path.name} ({size}, {seconds} s)", flush=True)
    partial = path.with_suffix(".part.mp4")
    ffmpeg("-f", "lavfi", "-i", f"testsrc2=size={size}:rate={source_rate or rate}:duration={seconds}",
           "-f", "lavfi", "-i", f"sine=frequency={440 + 10 * seed}:sample_rate=48000:duration={seconds}",
           "-c:v", "libx264", "-preset", "ultrafast", "-g", str(rate * 2), "-pix_fmt", "yuv420p", "-c:a", "aac", "-ac", "2", "-shortest", str(partial))
    partial.replace(path)


def percentile(values, q):
    ordered = sorted(values)
    return ordered[min(len(ordered) - 1, int(round(q * (len(ordered) - 1))))]


def fresh(work, name):
    """An empty workspace root that can reach the media folder by a relative path.

    An engine that has just closed, or one of its decoders, can still hold
    a file in the old root for a moment; on Windows that file cannot be
    deleted until it lets go, so the removal is tried again for a while."""
    root = work / name
    for attempt in range(50):
        try:
            if root.exists():
                shutil.rmtree(root)
            root.mkdir(parents=True)
            return root
        except OSError as e:
            if attempt == 49:
                sys.exit(f"cannot empty {root}: {e}")
            time.sleep(0.1)


def link_media(root, media, names):
    """Media must be inside the root: hard-link it in, or copy where links are refused."""
    for name in names:
        try:
            os.link(media / name, root / name)
        except OSError:
            shutil.copyfile(media / name, root / name)


def imports(server, work, media, long_name, tag):
    root = fresh(work, "imports")
    batch = [f"batch-{i:02}.mp4" for i in range(20)]
    link_media(root, media, ["clip.mp4", long_name] + batch)
    engine = Engine(server, root, cache=False)
    out = {}
    engine.call("project_create", project="one.toma", width=1920, height=1080, frame_rate=30)
    out["import_clip_ms"] = engine.timed("media_import", project="one.toma", path="clip.mp4")[0]
    out[f"{tag}import_long_ms"] = engine.timed("media_import", project="one.toma", path=long_name)[0]
    engine.call("project_create", project="serial.toma", width=1920, height=1080, frame_rate=30)
    start = time.perf_counter()
    for name in batch:
        engine.call("media_import", project="serial.toma", path=name)
    out["import_batch20_serial_ms"] = (time.perf_counter() - start) * 1000
    engine.call("project_create", project="burst.toma", width=1920, height=1080, frame_rate=30)
    out["import_batch20_burst_ms"] = engine.burst([("media_import", {"project": "burst.toma", "path": name}) for name in batch])
    engine.close()
    # The same twenty in one media_import_many, in a new server so every file is hashed again.
    engine = Engine(server, root, cache=False)
    engine.call("project_create", project="many.toma", width=1920, height=1080, frame_rate=30)
    out["import_batch20_many_ms"], many = engine.timed("media_import_many", project="many.toma", paths=batch)
    if many["imported"] != 20:
        sys.exit(f"media_import_many: {many['failed']} failed")
    engine.close()
    return out


def seek(server, work, media, long_name, frames, tag):
    root = fresh(work, "seek")
    link_media(root, media, [long_name])
    setup = Engine(server, root, cache=False)
    # A canvas of another size than the file, so every frame is composited and can be cached.
    setup.call("project_create", project="long.toma", width=640, height=360, frame_rate=30)
    info = setup.call("media_import", project="long.toma", path=long_name)
    seconds = frames // 30
    setup.call("edit_apply", project="long.toma", expected_revision=0, ops=[{"op": "add_clip", "id": "long", "media": info["hash"], "stream": "video", "start": "0", "duration": str(seconds)}])
    setup.close()
    out = {}
    for where, frame in (("start", 30), ("middle", frames // 2), ("end", frames - 60)):
        engine = Engine(server, root, cache=False)  # a new process has decoded nothing
        out[f"{tag}seek_cold_{where}_ms"] = engine.timed("render_png", project="long.toma", output="seek.png", frame=frame, overwrite=True)[0]
        out[f"{tag}seek_next_{where}_ms"] = engine.timed("render_png", project="long.toma", output="seek.png", frame=frame + 1, overwrite=True)[0]
        if where == "start":
            # A jump across the file in a server that has already opened it: what a scrub feels like.
            out[f"{tag}seek_jump_ms"] = engine.timed("render_png", project="long.toma", output="seek.png", frame=frames * 3 // 4, overwrite=True)[0]
        engine.close()
    engine = Engine(server, root, cache=True)
    engine.call("render_png", project="long.toma", output="seek.png", frame=frames // 2, overwrite=True)
    out[f"{tag}preview_warm_ms"], again = engine.timed("render_png", project="long.toma", output="seek.png", frame=frames // 2, overwrite=True)
    if again.get("reuse", {}).get("reused") != 1:
        sys.exit(f"the warm preview did not come from the frame cache: {again.get('reuse')}")
    engine.close()
    # A new process asked for that same cached frame: all it has to do is find the
    # file and check it is the one imported, which reads a stamp, not the file.
    engine = Engine(server, root, cache=True)
    out[f"{tag}first_use_cached_ms"], again = engine.timed("render_png", project="long.toma", output="seek.png", frame=frames // 2, overwrite=True)
    if again.get("reuse", {}).get("reused") != 1:
        sys.exit(f"the first use in a new process did not come from the frame cache: {again.get('reuse')}")
    # A 29.97 fps file on a 30 fps timeline of the file's own size: the frame is the
    # source frame itself, with nothing drawn, and the same preview again must still be kept.
    link_media(root, media, ["ntsc.mp4"])
    engine.call("project_create", project="ntsc.toma", width=1280, height=720, frame_rate=30)
    info = engine.call("media_import", project="ntsc.toma", path="ntsc.mp4")
    engine.call("edit_apply", project="ntsc.toma", expected_revision=0, ops=[{"op": "add_clip", "media": info["hash"], "stream": "video", "start": "0", "duration": "19"}])
    engine.call("render_png", project="ntsc.toma", output="seek.png", frame=400, overwrite=True)
    out["preview_warm_source_ms"], again = engine.timed("render_png", project="ntsc.toma", output="seek.png", frame=400, overwrite=True)
    if again.get("reuse", {}).get("reused") != 1:
        sys.exit(f"the warm preview of a source frame did not come from the frame cache: {again.get('reuse')}")
    engine.close()
    return out


def agent(server, work, media):
    root = fresh(work, "agent")
    link_media(root, media, ["small.mp4"])
    engine = Engine(server, root, cache=False)
    P = "many.toma"
    engine.call("project_create", project=P, width=320, height=180, frame_rate=30)
    info = engine.call("media_import", project=P, path="small.mp4")
    # 100 pictures and their 100 sounds, end to end, in batches of twenty clips.
    revision = 0
    for batch in range(10):
        ops = []
        for i in range(batch * 10, batch * 10 + 10):
            for stream in ("video", "audio"):
                ops.append({"op": "add_clip", "id": f"{stream[0]}{i:03}", "media": info["hash"], "stream": stream, "start": str(i * 2), "duration": "2"})
        revision = engine.call("edit_apply", project=P, expected_revision=revision, ops=ops, label=f"Batch {batch}")["revision"]
    out, calls = {}, 20
    for name, tool in (("status", "project_status"), ("inspect", "timeline_inspect"), ("history", "history_list")):
        out[f"agent_{name}_p95_ms"] = percentile([engine.timed(tool, project=P)[0] for _ in range(calls)], 0.95)
    out["agent_status_full_p95_ms"] = percentile([engine.timed("project_status", project=P, detail="full")[0] for _ in range(calls)], 0.95)
    apply_ms, undo_ms, redo_ms = [], [], []
    for n in range(calls):
        move = [{"op": "move_clip", "id": "v099", "start": str(198 + 1 + n % 2)}, {"op": "move_clip", "id": "a099", "start": str(198 + 1 + n % 2)}]
        ms, made = engine.timed("edit_apply", project=P, expected_revision=revision, ops=move, label="Move the last shot")
        apply_ms.append(ms)
        ms, made = engine.timed("edit_undo", project=P, expected_revision=made["revision"])
        undo_ms.append(ms)
        ms, made = engine.timed("edit_redo", project=P, expected_revision=made["revision"])
        redo_ms.append(ms)
        revision = engine.call("edit_undo", project=P, expected_revision=made["revision"])["revision"]
    out["agent_edit_apply_p95_ms"] = percentile(apply_ms, 0.95)
    out["agent_edit_undo_p95_ms"] = percentile(undo_ms, 0.95)
    out["agent_edit_redo_p95_ms"] = percentile(redo_ms, 0.95)
    # The text a model is given, not the whole reply line, which carries the result twice.
    wire = engine.raw("project_status", project=P)
    out["status_wire_bytes"] = len(wire)
    reply = json.loads(wire.decode("utf-8"))
    if reply.get("id") != engine.id or reply.get("result", {}).get("isError", True):
        sys.exit(f"project_status size request failed: {reply}")
    size = sum(len(part.get("text", "").encode("utf-8")) for part in reply["result"]["content"])
    out["status_bytes"] = size
    out["status_tokens"] = size / 4  # the usual estimate for JSON: four bytes a token
    engine.close()
    start = time.perf_counter()
    engine = Engine(server, root, cache=False)
    engine.call("project_status", project=P)
    out["open_project_ms"] = (time.perf_counter() - start) * 1000
    engine.close()
    return out


def cpu_seconds(pid):
    """Processor time a process has used so far, or None where it cannot be read."""
    try:
        if os.name == "nt":
            import ctypes
            from ctypes import wintypes
            kernel = ctypes.WinDLL("kernel32", use_last_error=True)
            kernel.OpenProcess.restype = wintypes.HANDLE
            handle = kernel.OpenProcess(0x1000, False, pid)  # PROCESS_QUERY_LIMITED_INFORMATION
            if not handle:
                return None
            times = [wintypes.FILETIME() for _ in range(4)]
            ok = kernel.GetProcessTimes(wintypes.HANDLE(handle), *[ctypes.byref(t) for t in times])
            kernel.CloseHandle(wintypes.HANDLE(handle))
            if not ok:
                return None
            return sum((t.dwHighDateTime << 32 | t.dwLowDateTime) for t in times[2:]) / 1e7
        fields = pathlib.Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
        return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")
    except Exception:
        return None


def live(server, work, media):
    root = fresh(work, "live")
    link_media(root, media, ["small.mp4"])
    app, other = Engine(server, root, cache=False), Engine(server, root, cache=False)
    P = "shared.toma"
    other.call("project_create", project=P, width=320, height=180, frame_rate=30)
    info = other.call("media_import", project=P, path="small.mp4")
    revision = 0
    for batch in range(10):
        ops = []
        for i in range(batch * 10, batch * 10 + 10):
            for stream in ("video", "audio"):
                ops.append({"op": "add_clip", "id": f"{stream[0]}{i:03}", "media": info["hash"], "stream": stream, "start": str(i * 2), "duration": "2"})
        revision = other.call("edit_apply", project=P, expected_revision=revision, ops=ops)["revision"]
    app.call("project_watch", project=P)
    out, notify, diff = {}, [], []
    for n in range(20):
        time.sleep(0.013 * (n % 5))  # land at different points of the watcher's interval
        move = [{"op": "move_clip", "id": "v099", "start": str(198 + 1 + n % 2)}, {"op": "move_clip", "id": "a099", "start": str(198 + 1 + n % 2)}]
        made = other.call("edit_apply", project=P, expected_revision=revision, ops=move)
        committed = time.perf_counter()
        note = json.loads(app.read().decode("utf-8"))
        notify.append((time.perf_counter() - committed) * 1000)
        if note.get("method") != "notifications/tomada/revision" or note["params"]["revision"] != made["revision"]:
            sys.exit(f"expected a notification of revision {made['revision']}: {note}")
        diff.append(other.timed("timeline_diff", project=P, from_revision=revision, to_revision=made["revision"])[0])
        revision = made["revision"]
    out["live_notify_p95_ms"] = percentile(notify, 0.95)
    out["live_diff_p95_ms"] = percentile(diff, 0.95)
    before = cpu_seconds(app.proc.pid)
    time.sleep(IDLE_SECONDS)
    after = cpu_seconds(app.proc.pid)
    if before is not None and after is not None:
        out["live_idle_cpu_percent"] = (after - before) / IDLE_SECONDS * 100

    # The first notice a watch gets, an outside commit made right after the
    # watch began: five times on a server that just started, five times after
    # unwatching and watching again. The worst of the ten.
    first = []

    def first_notice(engine):
        nonlocal revision
        move = [{"op": "move_clip", "id": "v099", "start": str(198 + 1 + len(first) % 2)}, {"op": "move_clip", "id": "a099", "start": str(198 + 1 + len(first) % 2)}]
        made = other.call("edit_apply", project=P, expected_revision=revision, ops=move)
        committed = time.perf_counter()
        note = json.loads(engine.read().decode("utf-8"))
        first.append((time.perf_counter() - committed) * 1000)
        if note.get("method") != "notifications/tomada/revision" or note["params"]["revision"] != made["revision"]:
            sys.exit(f"expected a notification of revision {made['revision']}: {note}")
        revision = made["revision"]

    app.call("project_unwatch", project=P)  # or it hears these commits too
    for _ in range(5):
        fresh_app = Engine(server, root, cache=False)
        fresh_app.call("project_watch", project=P)
        first_notice(fresh_app)
        fresh_app.close()
    for _ in range(5):
        time.sleep(0.3)  # long enough for the server to have parked
        app.call("project_watch", project=P)
        first_notice(app)
        app.call("project_unwatch", project=P)
    out["live_first_notify_ms"] = max(first)
    app.close()
    other.close()
    return out


def render(server, work, media):
    root = fresh(work, "render")
    link_media(root, media, ["clip.mp4"])
    engine = Engine(server, root, cache=False)
    P = "hd.toma"
    engine.call("project_create", project=P, width=1920, height=1080, frame_rate=30)
    info = engine.call("media_import", project=P, path="clip.mp4")
    engine.call("edit_apply", project=P, expected_revision=0, ops=[
        {"op": "add_clip", "media": info["hash"], "stream": "video", "start": "0", "duration": "5"},
        {"op": "add_clip", "media": info["hash"], "stream": "audio", "start": "0", "duration": "5"}])
    out = {}
    ms, _ = engine.timed("render_range", project=P, output="hd.mp4", start=0, end=5, overwrite=True)
    out["render_1080p_ms_per_second"] = ms / 5
    # The same shot placed with a transform: every frame goes through the compositor.
    placed = {"op": "set_transform", "x": 120, "y": -60, "scale": 0.5, "rotation": 12, "opacity": 0.8, "framing": "fit"}
    status = engine.call("project_status", project=P, detail="full")
    shot = next(c["id"] for c in status["state"]["timeline"]["clips"] if c["stream"] == "video")
    made = engine.call("edit_apply", project=P, expected_revision=1, ops=[dict(placed, clip=shot)])
    ms, _ = engine.timed("render_range", project=P, output="hd.mp4", start=0, end=5, overwrite=True)
    out["render_1080p_transformed_ms_per_second"] = ms / 5
    # Two layers: the shot full frame, and the shot again as a translucent inset above it.
    made = engine.call("edit_undo", project=P, expected_revision=made["revision"])
    made = engine.call("edit_apply", project=P, expected_revision=made["revision"], ops=[
        {"op": "add_clip", "id": "inset", "media": info["hash"], "stream": "video", "track": 1, "start": "0", "duration": "5"},
        {"op": "set_transform", "clip": "inset", "x": 480, "y": 270, "scale": 0.4, "opacity": 0.8}])
    ms, _ = engine.timed("render_range", project=P, output="hd.mp4", start=0, end=5, overwrite=True)
    out["render_1080p_inset_ms_per_second"] = ms / 5
    engine.close()
    return out


def hd_project(engine, transformed):
    project = "hd.toma"
    engine.call("project_create", project=project, width=1920, height=1080, frame_rate=30)
    info = engine.call("media_import", project=project, path="clip.mp4")
    ops = [dict(op="add_clip", id="sound", media=info["hash"], stream="audio", start="0", duration="10")]
    for clip, start in (("left", "0"), ("right", "5")):
        ops.append(dict(op="add_clip", id=clip, media=info["hash"], stream="video",
                        start=start, source_in=start, duration="5"))
        if transformed:
            ops.append(placement(clip))
    engine.call("edit_apply", project=project, expected_revision=0, ops=ops)
    return project


def placement(clip, x=120):
    return dict(op="set_transform", clip=clip, x=x, y=-60, scale=0.5, rotation=12, opacity=0.8, framing="fit")


def preview1080(server, work, media):
    root = fresh(work, "preview1080")
    link_media(root, media, ["clip.mp4"])
    with Engine(server, root, cache=False) as setup:
        project = hd_project(setup, False)
    out = {}
    args = dict(project=project, frame=90, output="frame.png", overwrite=True)
    start = time.perf_counter()
    with Engine(server, root) as engine:
        first = engine.call("render_png", **args)
        out["first_frame_spawn_to_png_ms"] = (time.perf_counter() - start) * 1000
        for row, kind in (("preview_warm_1080p_direct_ms", "direct"), ("preview_warm_1080p_ms", "rendered")):
            if kind == "rendered":
                engine.call("edit_apply", project=project, expected_revision=1, ops=[placement("left")])
                first = engine.call("render_png", **args)
            out[row], again = engine.timed("render_png", **args)
            if (first["reuse"][kind] != 1 or again["reuse"]["reused"] != 1
                    or any(first[k] != again[k] for k in ("pixels_sha256", "file_sha256"))):
                sys.exit(f"{row}: wrong preview or reuse: {first['reuse']} -> {again['reuse']}")
        # The same inset blurred: drawing it again from the project, which
        # frames, blurs and places the picture on the GPU.
        engine.call("edit_apply", project=project, expected_revision=2,
                    ops=[dict(op="add_effect", clip="left", effect="blur", radius=30)])
        engine.call("render_png", clean=True, **args)
        out["preview_blur_1080p_clean_ms"], blurred = engine.timed("render_png", clean=True, **args)
        if blurred["reuse"]["rendered"] != 1 or blurred["pixels_sha256"] == again["pixels_sha256"]:
            sys.exit(f"preview_blur_1080p_clean_ms: not a blurred drawing: {blurred['reuse']}")
        # The inset animated: its scale and blur from keys, worked out for the frame.
        engine.call("edit_apply", project=project, expected_revision=3, ops=[
            dict(op="set_keyframe", clip="left", property="scale", at=0, value=0.3),
            dict(op="set_keyframe", clip="left", property="scale", at=5, value=0.6, ease="smooth"),
            dict(op="set_keyframe", clip="left", property="effect", effect=f"fx-3-0", param="radius", at=0, value=0),
            dict(op="set_keyframe", clip="left", property="effect", effect=f"fx-3-0", param="radius", at=5, value=30)])
        engine.call("render_png", clean=True, **args)
        out["preview_keyed_1080p_clean_ms"], keyed = engine.timed("render_png", clean=True, **args)
        if keyed["reuse"]["rendered"] != 1 or keyed["pixels_sha256"] == blurred["pixels_sha256"]:
            sys.exit(f"preview_keyed_1080p_clean_ms: not a keyed drawing: {keyed['reuse']}")
        # The cut between the two shots dissolved: at the cut both are drawn,
        # the one going out past its out point and the keyed, blurred one under it.
        cut = dict(args, frame=150)
        plain = engine.call("render_png", clean=True, **cut)
        engine.call("edit_apply", project=project, expected_revision=4, ops=[
            dict(op="add_transition", transition="dissolve", **{"from": "left"}, to="right", before=1, after=1)])
        engine.call("render_png", clean=True, **cut)
        out["preview_dissolve_1080p_clean_ms"], dissolved = engine.timed("render_png", clean=True, **cut)
        if dissolved["reuse"]["rendered"] != 1 or dissolved["pixels_sha256"] == plain["pixels_sha256"]:
            sys.exit(f"preview_dissolve_1080p_clean_ms: not a dissolve: {dissolved['reuse']}")
        # A two-line caption over the dissolve, shaped, wrapped and drawn with its soft shadow.
        engine.call("edit_apply", project=project, expected_revision=5, ops=[
            dict(op="add_cue", start="149/30", end="151/30",
                 text="Captions are shaped and drawn on the frame itself, wrapped to the width of the picture")])
        engine.call("render_png", clean=True, **cut)
        out["preview_captioned_1080p_clean_ms"], captioned = engine.timed("render_png", clean=True, **cut)
        if captioned["reuse"]["rendered"] != 1 or captioned["pixels_sha256"] == dissolved["pixels_sha256"]:
            sys.exit(f"preview_captioned_1080p_clean_ms: not a captioned frame: {captioned['reuse']}")
    return out


def export10(server, work, media):
    """Two five-second shots. Changing only sound forces a new file with all picture hits."""
    root = fresh(work, "export10")
    link_media(root, media, ["clip.mp4"])
    out = {}
    with Engine(server, root) as engine:
        project = hd_project(engine, True)

        def render_case(name, hits, clean=False):
            path = root / (name + ".mp4")
            out[f"export_{name}_10s_ms"], result = engine.timed(
                "render_range", project=project, output=path.name, start=0, end=10, clean=clean)
            reuse = result["reuse"]
            if (reuse["reused"], reuse["rendered"], reuse["direct"]) != (hits, 300 - hits, 0):
                sys.exit(f"{name}: expected {hits} cache hits, got {reuse}")
            # Delivery verification is outside the timer.
            digest = hashlib.sha256()
            with path.open("rb") as f:
                for block in iter(lambda: f.read(1024 * 1024), b""):
                    digest.update(block)
            if digest.hexdigest() != result["file_sha256"]:
                sys.exit(f"{name}: file digest disagrees with engine")
            return result["frames_sha256"], result["audio_sha256"], result["file_sha256"]

        cold = render_case("cold", 0)
        if render_case("repeat", 300) != cold or render_case("clean", 0, clean=True) != cold:
            sys.exit("repeat or clean export differs from cold export")
        engine.call("edit_apply", project=project, expected_revision=1,
                    ops=[dict(op="set_clip_gain", clip="sound", gain_db=-6)])
        sound = render_case("frame_cache_only", 300)
        if sound[0] != cold[0] or sound[1] == cold[1] or sound[2] == cold[2]:
            sys.exit("audio edit must change sound and file only")
        engine.call("edit_apply", project=project, expected_revision=2, ops=[placement("right", -120)])
        edited = render_case("edited", 150)
        if edited[0] == sound[0] or edited[1] != sound[1] or edited[2] == sound[2]:
            sys.exit("picture edit must change frames and file only")
        if render_case("edited_clean", 0, clean=True) != edited:
            sys.exit("partially cached edit differs from clean export")
    return out


def pcm(server, work, media):
    root = fresh(work, "pcm")
    link_media(root, media, ["clip.mp4"])
    P, window = "pcm.toma", 24000  # half a second at 48 kHz
    out = {}
    with Engine(server, root) as engine:
        engine.call("project_create", project=P, width=320, height=180, frame_rate=30)
        clip = engine.call("media_import", project=P, path="clip.mp4")["hash"]
        ops = [
            {"op": "add_clip", "id": "bed", "media": clip, "stream": "audio", "track": 0, "start": "0", "duration": "10"},
            {"op": "add_clip", "id": "voice", "media": clip, "stream": "audio", "track": 1, "start": "2", "source_in": "1", "duration": "6"},
            {"op": "set_fade", "clip": "bed", "fade_in": "1/2", "fade_out": "1"},
            {"op": "set_clip_gain", "clip": "voice", "gain_db": -3},
            {"op": "set_track", "track": 1, "role": "dialogue"},
            {"op": "set_duck", "track": 0, "by": ["dialogue"], "depth_db": -9},
        ]
        revision = engine.call("edit_apply", project=P, expected_revision=0, ops=ops)["revision"]
        ask = lambda start, **more: engine.timed("render_pcm_window", project=P, revision=revision, start_sample=start, n_samples=window, **more)
        out["pcm_window_miss_ms"], first = ask(96000, clean=True)
        import base64
        if hashlib.sha256(base64.b64decode(first["pcm"], validate=True)).hexdigest() != first["audio_sha256"] or first["end_sample"] != 96000 + window:
            sys.exit(f"render_pcm_window: wrong window {first['first_sample']}..{first['end_sample']}")
        for start in range(0, 480000, window):  # keep every decoded piece
            ask(start)
        hits = [ask((k * 37003) % (480000 - window))[0] for k in range(20)]
        out["pcm_window_hit_p95_ms"] = percentile(hits, 0.95)

    # A settled seek: decode three seconds ahead in a new server, then play from there.
    root = fresh(work, "pcm_prewarm")
    link_media(root, media, ["clip.mp4"])
    with Engine(server, root) as engine:
        engine.call("project_create", project=P, width=320, height=180, frame_rate=30)
        clip = engine.call("media_import", project=P, path="clip.mp4")["hash"]
        revision = engine.call("edit_apply", project=P, expected_revision=0, ops=ops)["revision"]
        out["audio_prewarm_3s_ms"], warmed = engine.timed("audio_prewarm", project=P, revision=revision, start_sample=240000, n_samples=144000)
        if warmed["sources"]["decoded"] != 2:
            sys.exit(f"audio_prewarm decoded {warmed['sources']} of two sources")
        out["pcm_window_prewarmed_ms"], played = engine.timed("render_pcm_window", project=P, revision=revision, start_sample=240000, n_samples=window)
        if played["sources"]["decoded"] != 0:
            sys.exit(f"a window after audio_prewarm decoded {played['sources']}")
    return out


def pcm_deep(server, work, media):
    """A window nine minutes into a ten-minute AAC source, the next piece read on,
    and an edit made by another server while the deep window decodes."""
    root = fresh(work, "pcm_deep")
    link_media(root, media, ["long-sound.m4a"])
    P, window, deep = "deep.toma", 24000, 9 * 60 * 48000 + 4321
    out = {}
    with Engine(server, root) as preview, Engine(server, root) as editor:
        preview.call("project_create", project=P, width=320, height=180, frame_rate=30)
        sound = preview.call("media_import", project=P, path="long-sound.m4a")["hash"]
        ops = [{"op": "add_clip", "id": "talk", "media": sound, "stream": "audio", "track": 0, "start": "0", "duration": "600"}]
        revision = preview.call("edit_apply", project=P, expected_revision=0, ops=ops)["revision"]
        editor.call("project_status", project=P)
        ask = lambda start: preview.timed("render_pcm_window", project=P, revision=revision, start_sample=start, n_samples=window)
        out["pcm_deep_seek_ms"], _ = ask(deep)
        # The first sample of the next piece of decoded sound: read on from the decoder left there.
        piece = 1 << 16
        out["pcm_deep_next_ms"], after = ask((deep // piece + 2) * piece)
        if after["sources"]["decoded"] != 1:
            sys.exit(f"the window after a deep one did not decode: {after['sources']}")

        # A player keeps a prewarm of the next seconds running while it asks
        # for windows: a window sent behind a prewarm that is decoding fresh
        # sound must not wait for all of it.
        waits = []
        played = deep
        for k in range(20):
            ahead = (60 + 20 * k) * 48000  # fresh sound each time, started from a seek
            preview.id += 1
            warm_id = preview.id
            preview.send({"jsonrpc": "2.0", "id": warm_id, "method": "tools/call", "params": {"name": "audio_prewarm", "arguments": {"project": P, "revision": revision, "start_sample": ahead, "n_samples": 3 * 48000}}})
            time.sleep(0.02)
            preview.id += 1
            start = time.perf_counter()
            preview.send({"jsonrpc": "2.0", "id": preview.id, "method": "tools/call", "params": {"name": "render_pcm_window", "arguments": {"project": P, "revision": revision, "start_sample": played, "n_samples": window}}})
            replies = [json.loads(preview.read().decode("utf-8")) for _ in range(2)]
            waits.append((time.perf_counter() - start) * 1000)
            if any(r.get("result", {}).get("isError", True) for r in replies) or replies[1]["result"]["structuredContent"]["sources"]["decoded"] != 0:
                sys.exit(f"a window during a prewarm: {replies}")
        out["pcm_window_during_prewarm_p99_ms"] = percentile(waits, 0.99)

        # The player's server decodes; the editing server is not held up by it.
        preview.id += 1
        preview.send({"jsonrpc": "2.0", "id": preview.id, "method": "tools/call", "params": {"name": "render_pcm_window", "arguments": {"project": P, "revision": revision, "start_sample": deep - 5 * 48000, "n_samples": window}}})
        time.sleep(0.025)
        out["edit_during_pcm_ms"], made = editor.timed("edit_apply", project=P, expected_revision=revision, ops=[{"op": "set_clip_gain", "clip": "talk", "gain_db": -3}])
        reply = json.loads(preview.read().decode("utf-8"))
        if reply.get("result", {}).get("isError", True) or reply["result"]["structuredContent"]["revision"] != revision:
            sys.exit(f"the window decoded during an edit is wrong: {reply}")
        if made["revision"] != revision + 1:
            sys.exit(f"edit_apply during a window made {made}")
    return out


def peaks(server, work, media):
    """media_peaks of an hour, cold and from the cache, and media_silences."""
    root = fresh(work, "peaks")
    link_media(root, media, ["hour-sound.m4a"])
    P = "peaks.toma"
    out = {}
    with Engine(server, root) as engine:
        engine.call("project_create", project=P, width=320, height=180, frame_rate=30)
        sound = engine.call("media_import", project=P, path="hour-sound.m4a")["hash"]
        out["peaks_60min_cold_ms"], made = engine.timed("media_peaks", project=P, media=sound, columns=2000)
        if made["cached"] or made["count"] != 2000:
            sys.exit(f"media_peaks of the hour: {made}")
    with Engine(server, root) as engine:
        out["peaks_60min_cached_ms"], read = engine.timed("media_peaks", project=P, media=sound, columns=2000)
        out["silences_60min_cached_ms"], quiet = engine.timed("media_silences", project=P, media=sound)
        if not read["cached"] or read["peaks"] != made["peaks"] or quiet["count"] < 59:
            sys.exit(f"cached peaks of the hour: {read['cached']}, {quiet['summary']}")
    return out


def speech(server, work, clip):
    """transcribe_track of a recorded clip on the CPU, the model loaded for the call."""
    root = fresh(work, "speech")
    shutil.copyfile(clip, root / clip.name)
    P = "speech.toma"
    out = {}
    with Engine(server, root) as engine:
        engine.call("project_create", project=P, width=320, height=180, frame_rate=30)
        sound = engine.call("media_import", project=P, path=clip.name)
        audio = sound["audio"]
        engine.call("edit_apply", project=P, expected_revision=0, ops=[dict(op="add_clip", id="voice", media=sound["hash"], stream="audio", track=0, start=0, source_in=0, duration=audio["end"])])
        out["transcribe_clip_cpu_ms"], got = engine.timed("transcribe_track", project=P, track=0, model="parakeet-tdt-0.6b-v3")
        if got["no_speech"] or got["device"] != "cpu":
            sys.exit(f"transcribe_clip_cpu_ms: no words, or not on the CPU: {got.get('device')}")
        seconds = audio["samples"] / audio["sample_rate"]
        print(f"speech: {len(got['words'])} words from {seconds:.1f} s, real-time factor {out['transcribe_clip_cpu_ms'] / 1000 / seconds:.3f}", flush=True)
    return out


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--server", required=True)
    ap.add_argument("--work", required=True, help="directory for media and workspaces; made if missing")
    ap.add_argument("--runs", type=int, default=5)
    ap.add_argument("--long", action="store_true")
    ap.add_argument("--only", default="imports,seek,agent,render,live,pcm")
    ap.add_argument("--machine", default=None, help="name in perf/baseline.json, such as vps or windows-reference")
    ap.add_argument("--check", action="store_true")
    ap.add_argument("--update", action="store_true")
    ap.add_argument("--reason", default=None, help="with --update: why the numbers changed")
    ap.add_argument("--json", default=None, help="also write the numbers to this file")
    ap.add_argument("--speech-clip", type=pathlib.Path, help="with --only speech: a recording of speech to transcribe")
    ap.add_argument("--timing-log", type=pathlib.Path, help="append TOMADA_TIMING stderr to this file")
    args = ap.parse_args()
    Engine.timing_log = args.timing_log
    if (args.check or args.update) and not args.machine:
        sys.exit("--check and --update need --machine")
    server = pathlib.Path(args.server).resolve()
    if not server.is_file():
        sys.exit(f"no server at {server}")
    work = pathlib.Path(args.work).resolve()
    media = work / "media"
    media.mkdir(parents=True, exist_ok=True)

    long_name, long_seconds = ("long-60min-1080p.mp4", 3600) if args.long else ("long-10min-720p.mp4", 600)
    tag = "long60_" if args.long else ""  # the hour-long file is its own set of paths
    selected = args.only.split(",")
    if set(selected) & {"imports", "render", "preview1080", "export10", "pcm"}:
        video(media / "clip.mp4", "1920x1080", 30, 10)
    if "pcm" in selected and not (media / "long-sound.m4a").is_file():
        print("making long-sound.m4a (10 min)", flush=True)
        ffmpeg("-f", "lavfi", "-i", "sine=frequency=220:sample_rate=48000:duration=600", "-af", "volume=0.3", "-c:a", "aac", "-ac", "2", str(media / "long-sound.part.m4a"))
        (media / "long-sound.part.m4a").replace(media / "long-sound.m4a")
    if "peaks" in selected and not (media / "hour-sound.m4a").is_file():
        print("making hour-sound.m4a (60 min)", flush=True)
        ffmpeg("-f", "lavfi", "-i", "aevalsrc=exprs=0.3*sin(2*PI*220*t)*gt(mod(t\\,60)\\,1):s=48000:d=3600", "-c:a", "aac", "-ac", "2", str(media / "hour-sound.part.m4a"))
        (media / "hour-sound.part.m4a").replace(media / "hour-sound.m4a")
    if set(selected) & {"agent", "live"}:
        video(media / "small.mp4", "320x180", 30, 2)
    if "seek" in selected:
        video(media / "ntsc.mp4", "1280x720", 30, 20, source_rate="30000/1001")
    if set(selected) & {"imports", "seek"}:
        video(media / long_name, "1920x1080" if args.long else "1280x720", 30, long_seconds)
    if "imports" in selected:
        for i in range(20):
            video(media / f"batch-{i:02}.mp4", "1920x1080", 30, 2, seed=i + 1)

    groups = {
        "preview1080": lambda: preview1080(server, work, media),
        "export10": lambda: export10(server, work, media),
        "pcm": lambda: {**pcm(server, work, media), **pcm_deep(server, work, media)},
        "imports": lambda: imports(server, work, media, long_name, tag),
        "seek": lambda: seek(server, work, media, long_name, long_seconds * 30, tag),
        "agent": lambda: agent(server, work, media),
        "render": lambda: render(server, work, media),
        "live": lambda: live(server, work, media),
        "peaks": lambda: peaks(server, work, media),
        "speech": lambda: speech(server, work, args.speech_clip.resolve()),
    }
    if "speech" in selected and not (args.speech_clip and args.speech_clip.is_file()):
        sys.exit("--only speech needs --speech-clip, a recording of speech")
    probe = Engine(server, fresh(work, "probe"), cache=False)
    engine_info = probe.info
    probe.close()
    samples = {}
    for name in selected:
        for run in range(args.runs):
            print(f"{name}: run {run + 1} of {args.runs}", flush=True)
            if Engine.timing_log:
                with Engine.timing_log.open("ab") as log:
                    log.write(f"\n=== {name} run {run + 1} ===\n".encode())
            for path, value in groups[name]().items():
                samples.setdefault(path, []).append(value)
    numbers = {path: round(statistics.median(values), 2) for path, values in samples.items()}

    baseline = json.loads(BASELINE.read_text()) if BASELINE.is_file() else {"budgets": {}, "machines": {}}
    budgets = baseline["budgets"]
    known = baseline["machines"].get(args.machine or "", {})
    before, waived = known.get("numbers", {}), known.get("waived", {})
    failed = []
    print(f"\nengine {engine_info['version']}, contract {engine_info['contract']}, {platform.system()} {platform.machine()}, median of {args.runs}")
    if args.machine:
        row = f"last updated {known['updated']} at contract {known.get('contract')}" if known else "no row yet: nothing to compare with but the budgets"
        print(f"baseline row: {args.machine} ({row})")
        if known.get("note"):
            print(f"note: {known['note']}")
    print(f"{'path':34} {'now':>10} {'budget':>9} {'baseline':>10}  verdict")
    for path, now in numbers.items():
        budget, was = budgets.get(path), before.get(path)
        verdict, fails = [], False
        if budget is not None and now > budget:
            # A waiver excuses the budget only. The baseline still holds.
            verdict.append(f"over budget, waived: {waived[path]}" if path in waived else "over budget")
            fails = path not in waived
        if was is not None and now > was * SLOWER and now - was > NOISE_MS:
            verdict.append(f"{(now / was - 1) * 100:.0f}% slower than baseline")
            fails = True
        if fails:
            failed.append(path)
        print(f"{path:34} {now:>10.2f} {budget if budget is not None else '-':>9} {was if was is not None else '-':>10}  {'; '.join(verdict) or 'ok'}")

    result = {"engine": engine_info, "system": f"{platform.system()} {platform.machine()}", "runs": args.runs, "numbers": numbers}
    if args.json:
        pathlib.Path(args.json).write_text(json.dumps(result, indent=2) + "\n")
    if args.update:
        entry = baseline["machines"].setdefault(args.machine, {"numbers": {}, "waived": {}})
        entry["numbers"].update(numbers)
        entry["contract"] = engine_info["contract"]
        entry["updated"] = time.strftime("%Y-%m-%d")
        if args.reason:
            entry.setdefault("reasons", []).append(f"{entry['updated']}: {args.reason}")
        BASELINE.parent.mkdir(exist_ok=True)
        BASELINE.write_text(json.dumps(baseline, indent=2) + "\n")
        print(f"\nbaseline for {args.machine} written to {BASELINE}")
    if args.check and failed:
        print(f"\n{len(failed)} path(s) failed against the {args.machine} row: {', '.join(failed)}")
        sys.exit(1)
    if args.check:
        print(f"\nevery path is within its budget and the {args.machine} baseline")


if __name__ == "__main__":
    main()
