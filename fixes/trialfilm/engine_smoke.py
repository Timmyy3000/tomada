#!/usr/bin/env python3
"""Smoke test of the engine as a desktop client uses it: one tomada-mcp
process on stdio, a disposable workspace, synthetic media.

    python3 scripts/engine_smoke.py --server target/release/tomada-mcp --root out/smoke
    py scripts\\engine_smoke.py --server target\\release\\tomada-mcp.exe --root out\\smoke

Standard library only, and written to run on Linux, macOS and Windows; only
Linux runs are recorded so far, so a failure elsewhere may be this script's
fault. The root
must not exist yet. FFmpeg must be on PATH, or named by TOMADA_FFMPEG and
TOMADA_FFPROBE (the engine reads the same two variables).

What it does, in order:

  1. makes a 3 s MP4 with picture and sound from FFmpeg's test sources
  2. starts the server, creates a .toma project, imports the MP4
  3. places the picture and its sound as two clips in one batch
  4. previews: one frame as PNG, one second as MP4, half a second as WAV
  5. moves both clips, then trims both ends of both, each as one batch
  6. undoes the trim and the move, and checks each state hash; cuts the
     picture and its sound in two in one batch, undoes that, redoes it
     and undoes it again; places a 44.1 kHz and a 96 kHz sound on a
     48 kHz timeline, checks the resampled mix against the hash every
     platform must give, and undoes that; makes the shot an inset with a
     transform, draws it, and undoes that; stores an effect file, tries
     it on a sheet, draws the shot with it and undoes that
  7. trims again, stops the server, starts a new one
  8. checks the project reopens to the same state and the same frame, and
     that its whole history replays
  9. checks three refusals a client will meet: a stale revision, a path
     outside the workspace, a trim past the end of the source

It prints one line per check and exits 1 if any failed. `--keep` leaves the
workspace in place; without it the workspace is removed after a clean run.
"""
import argparse, base64, hashlib, json, os, pathlib, shutil, struct, subprocess, sys, time, wave


class Engine:
    """One tomada-mcp process. One request at a time: write a line, read a line."""

    def __init__(self, server, root):
        # Bytes, not text: the framing is one UTF-8 JSON object per line, ended by "\n".
        self.proc = subprocess.Popen([str(server), "--root", str(root)], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.id = 0
        self.notes = []  # notifications of watched projects, in the order they came
        init = self.request("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "engine_smoke", "version": "0"}})
        self.info = init["serverInfo"]
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def send(self, message):
        self.proc.stdin.write(json.dumps(message).encode("utf-8") + b"\n")
        self.proc.stdin.flush()

    def request(self, method, params):
        self.id += 1
        self.send({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params})
        while True:
            line = self.proc.stdout.readline()
            if not line:
                sys.exit(f"the server closed its output during {method} (exit code {self.proc.poll()})")
            reply = json.loads(line.decode("utf-8"))
            if "id" in reply:
                break
            self.notes.append(reply)  # a notification: it has a method and no id
        if reply.get("id") != self.id or "error" in reply:
            sys.exit(f"{method}: {reply}")
        return reply["result"]

    def call(self, tool, **arguments):
        """The tool's result. A refusal ends the run."""
        body, failed = self.attempt(tool, **arguments)
        if failed:
            sys.exit(f"{tool} was refused: {json.dumps(body)}")
        return body

    def attempt(self, tool, **arguments):
        """(result or error, whether it was refused)."""
        result = self.request("tools/call", {"name": tool, "arguments": arguments})
        return result["structuredContent"], result["isError"]

    def close(self):
        """Closing stdin is how a client stops the server; it exits with 0."""
        self.proc.stdin.close()
        return self.proc.wait(timeout=60)


class Checks:
    def __init__(self):
        self.failed = 0
        self.count = 0

    def __call__(self, what, ok, detail=""):
        self.count += 1
        self.failed += not ok
        print(f"{'ok  ' if ok else 'FAIL'} {what}{'' if ok or not detail else ': ' + str(detail)}", flush=True)


def sha256(path):
    return hashlib.sha256(pathlib.Path(path).read_bytes()).hexdigest()


def tone_wav(path, rate, hz):
    """One second of a 16-bit mono triangle wave, made with whole numbers
    only, so the file is the same bytes on every machine."""
    period = rate * 2  # in half-samples of hz, so any whole hz fits
    frames = bytearray()
    for n in range(rate):
        phase = (2 * n * hz) % period
        level = phase if phase < period // 2 else period - phase  # 0 .. rate
        frames += struct.pack("<h", (level * 16000) // rate - 8000)
    with wave.open(str(path), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(rate)
        w.writeframes(bytes(frames))


# SHA-256 of the samples of step 6's resampled mix. The resampler promises
# the same bits on every platform; a different hash on yours is a finding.
RESAMPLED_SHA256 = "eb41e90fe37b04d26582dbe418ee0d5a338291f1e2f719f3e4aef81f824bc9d0"


def clips(status):
    return {c["id"]: c for c in status["state"]["timeline"]["clips"]}


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--server", required=True, help="path to tomada-mcp (tomada-mcp.exe on Windows)")
    ap.add_argument("--root", required=True, help="workspace directory to create; must not exist")
    ap.add_argument("--keep", action="store_true", help="leave the workspace in place after a clean run")
    args = ap.parse_args()
    server = pathlib.Path(args.server).resolve()
    if not server.is_file():
        sys.exit(f"no server at {server}")
    root = pathlib.Path(args.root).resolve()
    root.mkdir(parents=True)  # fails if it exists: the smoke test never writes into an existing directory
    check = Checks()
    P = "smoke.toma"

    # 1. Synthetic media, inside the workspace: every path the engine takes is relative to the root.
    ffmpeg = os.environ.get("TOMADA_FFMPEG") or "ffmpeg"
    made = subprocess.run(
        [ffmpeg, "-hide_banner", "-nostdin", "-v", "error", "-y",
         "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=30:duration=3",
         "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=3",
         "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-ac", "2", "-shortest", str(root / "clip.mp4")],
        capture_output=True, text=True)
    if made.returncode != 0:
        sys.exit(f"ffmpeg could not make the sample: {made.stderr.strip()}")

    # 2. Start, create, import.
    engine = Engine(server, root)
    print(f"server {engine.info['name']} {engine.info['version']}, contract {engine.info['contract']}", flush=True)
    created = engine.call("project_create", project=P, width=320, height=180, frame_rate=30, audio_rate=48000)
    check("a new project is at revision 0", created["revision"] == 0, created)
    check("the project file is in the workspace", (root / P).is_file())
    engine.call("project_watch", project=P)
    session = engine.call("app_session")
    check("the server says where it may read and write", bool(session["roots"]) and pathlib.Path(session["roots"][0]).samefile(root), session)
    if os.name == "nt":
        # Windows names are not case sensitive, and dialogs hand out the long \\?\ form.
        full = str((root / P).resolve())
        check("a project is found by its full path in another case", engine.call("project_status", project=full.swapcase())["revision"] == 0)
        check("and by the long form of its path", engine.call("project_status", project="\\\\?\\" + full)["revision"] == 0)
    media = engine.call("media_import", project=P, path="clip.mp4")
    check("the MP4 has picture and sound", bool(media.get("video")) and bool(media.get("audio")), media)

    # 3. Picture and sound as two clips, one batch, one revision.
    pair = lambda stream, cid: {"op": "add_clip", "id": cid, "media": media["hash"], "stream": stream, "track": 0, "start": 0, "source_in": "1/2", "duration": 2}
    added = engine.call("edit_apply", project=P, expected_revision=0, ops=[pair("video", "shot"), pair("audio", "shot-sound")], label="Place the shot with its sound")
    check("the pair is one revision", added["revision"] == 1, added)
    # The watch started above reports this commit, as this server's own, on a line of its own.
    deadline = time.time() + 5
    while not any(n.get("method") == "notifications/tomada/revision" for n in engine.notes) and time.time() < deadline:
        time.sleep(0.05)
        engine.request("ping", {})
    told = [n["params"] for n in engine.notes if n.get("method") == "notifications/tomada/revision"]
    check("a watched project reports the commit", bool(told) and (told[-1]["revision"], told[-1]["own"], told[-1].get("author")) == (1, True, "engine_smoke"), engine.notes)
    change = engine.call("timeline_diff", project=P, from_revision=0, to_revision=1)
    check("the diff from before it is the two clips", sorted(c["id"] for c in change["clips"]["added"]) == ["shot", "shot-sound"] and change["state_hash"] == added["state_hash"], change)
    engine.call("project_unwatch", project=P)
    seen = engine.call("timeline_inspect", project=P)
    check("the timeline is 2 s: 60 frames, 96000 samples", (seen["duration"], seen["frames"], seen["samples"]) == ("2", 60, 96000), (seen["duration"], seen["frames"], seen["samples"]))

    # 4. Previews.
    frame = engine.call("render_png", project=P, output="frame.png", frame=15)
    check("a frame renders to a PNG", pathlib.Path(frame["path"]).read_bytes()[:8] == b"\x89PNG\r\n\x1a\n", frame.get("path"))
    first_frame_hash = sha256(frame["path"])
    preview = engine.call("render_range", project=P, output="preview.mp4", start=0, end=1)
    check("one second renders to an MP4 with sound", pathlib.Path(preview["path"]).stat().st_size > 1000 and preview["end_frame"] - preview["first_frame"] == 30, preview.get("path"))
    # Progress for a call that asks for it, before its reply; a cancelled call answers cancelled and writes nothing.
    before = len(engine.notes)
    engine.request("tools/call", {"name": "render_range", "arguments": {"project": P, "output": "progress.mp4", "start": 0, "end": 1}, "_meta": {"progressToken": "smoke"}})
    steps = [n["params"]["progress"] for n in engine.notes[before:] if n.get("method") == "notifications/progress" and n["params"]["progressToken"] == "smoke"]
    check("a render with a progress token reports rising progress up to 100 before it replies", bool(steps) and steps == sorted(set(steps)) and steps[-1] == 100, steps)
    engine.send({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": engine.id + 1, "reason": "smoke"}})
    stopped = engine.request("tools/call", {"name": "render_range", "arguments": {"project": P, "output": "cancelled.mp4"}})
    check("a cancelled render answers cancelled and leaves no file", stopped["isError"] and stopped["structuredContent"]["error"]["code"] == "cancelled" and not (root / "cancelled.mp4").exists(), stopped["structuredContent"])
    sound = engine.call("render_audio", project=P, output="preview.wav", start=0, end="1/2")
    check("half a second of sound renders to a WAV", pathlib.Path(sound["path"]).read_bytes()[:4] == b"RIFF" and sound["end_sample"] - sound["first_sample"] == 24000, sound.get("path"))
    # A player's sound: the second half second, which nothing has decoded yet, decoded ahead;
    # then a window of it is read, not decoded, and is the samples a clean render writes.
    pinned = engine.call("project_status", project=P)["revision"]
    warmed = engine.call("audio_prewarm", project=P, revision=pinned, start_sample=48000, n_samples=48000)
    played = engine.call("render_pcm_window", project=P, revision=pinned, start_sample=48000, n_samples=24000)
    clean = engine.call("render_audio", project=P, output="window-reference.wav", start=1, end="3/2", clean=True)
    check("audio_prewarm decodes what is not yet decoded, and the window after it is read and is the clean render's samples",
          warmed["sources"]["decoded"] >= 1 and played["sources"]["decoded"] == 0 and base64.b64decode(played["pcm"]) == pathlib.Path(clean["path"]).read_bytes()[-24000 * 8:],
          (warmed["sources"], played["sources"]))
    # Faders: a track level and the master level, one edit; the peak falls by both; one undo restores it all.
    track = clips(engine.call("project_status", project=P, detail="full"))["shot-sound"]["track"]
    faded = engine.call("edit_apply", project=P, expected_revision=1, ops=[{"op": "set_track", "track": track, "gain_db": -6}, {"op": "set_master_gain", "gain_db": -4}], label="Faders down")
    quieter = engine.call("render_audio", project=P, output="faders.wav", start=0, end="1/2")
    drop = quieter["sample_peak_dbfs"] - sound["sample_peak_dbfs"]
    check("a track level of -6 dB and a master level of -4 dB lower the peak by 10 dB", abs(drop + 10) < 0.001, drop)
    faders_undo = engine.call("edit_undo", project=P, expected_revision=faded["revision"])
    check("undo puts both faders back", faders_undo["state_hash"] == added["state_hash"] and sha256(engine.call("render_audio", project=P, output="faders-undo.wav", start=0, end="1/2")["path"]) == sha256(sound["path"]), faders_undo)

    # 5. Move both, then trim both ends of both. Each is one batch: all of it happens or none.
    both = lambda op: [dict(op, id="shot"), dict(op, id="shot-sound")]
    moved = engine.call("edit_apply", project=P, expected_revision=faders_undo["revision"], ops=both({"op": "move_clip", "delta_frames": 15}), label="Move the shot half a second later")
    now = clips(engine.call("project_status", project=P, detail="full"))
    check("both clips start at 1/2 s", [now[c]["start"] for c in ("shot", "shot-sound")] == ["1/2", "1/2"], now)
    trims = both({"op": "trim_clip", "edge": "start", "delta_frames": 6}) + both({"op": "trim_clip", "edge": "end", "delta_frames": -6})
    trimmed = engine.call("edit_apply", project=P, expected_revision=moved["revision"], ops=trims, label="Trim six frames off each end")
    now = clips(engine.call("project_status", project=P, detail="full"))
    check("both clips are 7/10 s .. 23/10 s, from 7/10 s of the source",
          all((now[c]["start"], now[c]["source_in"], now[c]["duration"]) == ("7/10", "7/10", "8/5") for c in ("shot", "shot-sound")), now)
    check("the stored trims carry the resolved time", trimmed["ops"][0] == {"op": "trim_clip", "id": "shot", "edge": "start", "to": "7/10"}, trimmed["ops"][0])

    # 6. Undo is a new revision that restores the earlier state exactly.
    undo_trim = engine.call("edit_undo", project=P, expected_revision=trimmed["revision"])
    check("undo restores the state before the trim", undo_trim["state_hash"] == moved["state_hash"] and undo_trim["undone_revision"] == trimmed["revision"], undo_trim)
    undo_move = engine.call("edit_undo", project=P, expected_revision=undo_trim["revision"])
    check("a second undo restores the state before the move", undo_move["state_hash"] == added["state_hash"], undo_move)
    again = engine.call("render_png", project=P, output="frame-again.png", frame=15)
    check("the same state draws the same frame", sha256(again["path"]) == first_frame_hash)
    # A cut through the picture and its sound changes no frame and no sample; one undo heals both.
    def seam(tag):
        frames = [sha256(engine.call("render_png", project=P, output=f"seam-{tag}-{k}.png", frame=k)["path"]) for k in (29, 30)]
        sound = engine.call("render_audio", project=P, output=f"seam-{tag}.wav", start="9/10", end="11/10")
        return frames, sha256(sound["path"])
    seam_before = seam("before")
    cut = engine.call("edit_apply", project=P, expected_revision=undo_move["revision"], ops=[{"op": "split_clip", "id": "shot", "frame": 30, "new_id": "shot-b"}, {"op": "split_clip", "id": "shot-sound", "frame": 30, "new_id": "shot-sound-b"}], label="Cut the shot at one second")
    halves = clips(engine.call("project_status", project=P, detail="full"))
    check("the cut makes four clips, the second pair from 3/2 s of the source", len(halves) == 4 and [halves[c]["source_in"] for c in ("shot-b", "shot-sound-b")] == ["3/2", "3/2"], halves)
    seam_after = seam("after")
    check("the frames either side of the cut are the frames they were", seam_after[0] == seam_before[0] and seam_before[0][0] != seam_before[0][1], (seam_before[0], seam_after[0]))
    check("the sound across the cut is the sound it was", seam_after[1] == seam_before[1])
    undo_move = engine.call("edit_undo", project=P, expected_revision=cut["revision"])
    check("one undo heals both cuts", undo_move["state_hash"] == added["state_hash"], undo_move)
    # Redo makes the cut again; a second redo has nothing to do; undo takes the redo back.
    redo = engine.call("edit_redo", project=P, expected_revision=undo_move["revision"])
    check("redo makes the undone cut again", redo["state_hash"] == cut["state_hash"] and redo["redone_revision"] == cut["revision"], redo)
    body, failed = engine.attempt("edit_redo", project=P, expected_revision=redo["revision"])
    check("with nothing left to redo, redo is refused", failed and body["error"]["code"] == "nothing_to_redo", body)
    undo_move = engine.call("edit_undo", project=P, expected_revision=redo["revision"])
    check("undo takes the redo back", undo_move["state_hash"] == added["state_hash"] and undo_move["undone_revision"] == redo["revision"], undo_move)
    # A transform makes the shot an inset; undoing it gives the full frame back.
    inset = engine.call("edit_apply", project=P, expected_revision=undo_move["revision"], ops=[{"op": "set_transform", "clip": "shot", "scale": 0.5, "x": 40, "y": -20}], label="Make the shot an inset")
    shot = clips(engine.call("project_status", project=P, detail="full"))["shot"]
    check("the clip holds its transform", shot.get("transform") == {"x": 40.0, "y": -20.0, "scale": 0.5, "rotation": 0.0, "opacity": 1.0}, shot)
    small = engine.call("render_png", project=P, output="frame-inset.png", frame=15)
    check("the inset draws a different frame", sha256(small["path"]) != first_frame_hash)
    undo_move = engine.call("edit_undo", project=P, expected_revision=inset["revision"])
    check("undoing the transform restores the state", undo_move["state_hash"] == added["state_hash"] and "transform" not in clips(engine.call("project_status", project=P, detail="full"))["shot"], undo_move)

    # An effect file: the engine's example under another name, checked, compiled, tried and put on the shot.
    example = engine.call("effect_read", effect="template")["source"]
    body, failed = engine.attempt("effect_create", project=P, source=example.replace('"name": "template"', '"name": "smoke_glow"').replace("let picture = sample(uv);", "let picture = smaple(uv);"))
    check("a mistake in an effect file is refused with its line", failed and body["error"]["code"] == "invalid_effect" and body["error"]["message"].startswith("line "), body)
    stored = engine.call("effect_create", project=P, source=example.replace('"name": "template"', '"name": "smoke_glow"'))
    sheet = engine.call("effect_test", project=P, effect="smoke_glow", output="effect-sheet.png", clip="shot")
    check("the effect draws the same in any order and nothing invalid", sheet["order_independent"] and not any(c["invalid_pixels"] or c["blank"] for c in sheet["cells"]), sheet)
    print(f"     one 1080p frame of it takes {sheet['ms_per_1080p_frame']} ms on {sheet['adapter']['name']}", flush=True)
    glowing = engine.call("edit_apply", project=P, expected_revision=undo_move["revision"], label="A glow on the shot", ops=[
        {"op": "add_effect", "clip": "shot", "effect": "smoke_glow", "id": "glow", "params": {"breathe": False}},
        {"op": "set_keyframe", "clip": "shot", "property": "effect", "effect": "glow", "param": "amount", "at": 0, "value": 0},
        {"op": "set_keyframe", "clip": "shot", "property": "effect", "effect": "glow", "param": "amount", "at": 1, "value": 1}])
    lit = [sha256(engine.call("render_png", project=P, output="frame-glow.png", frame=k, overwrite=True)["path"]) for k in (0, 15)]
    check("it is drawn with its keys: not yet at the first frame, and at frame 15", lit[1] != first_frame_hash and len(set(lit)) == 2 and glowing["ops"][0]["hash"] == stored["hash"], lit)
    undo_move = engine.call("edit_undo", project=P, expected_revision=glowing["revision"])
    check("undoing the effect restores the state", undo_move["state_hash"] == added["state_hash"], undo_move)

    # Two sounds at other rates. The engine resamples them where it decodes them.
    tone_wav(root / "cd.wav", 44100, 441)
    tone_wav(root / "high.wav", 96000, 1000)
    rated = [engine.call("media_import", project=P, path=name) for name in ("cd.wav", "high.wav")]
    check("the imports say 44100 and 96000 Hz", [m["audio"]["sample_rate"] for m in rated] == [44100, 96000], [m.get("audio") for m in rated])
    placed = engine.call("edit_apply", project=P, expected_revision=undo_move["revision"], label="Two sounds at other rates", ops=[
        {"op": "add_clip", "id": "cd", "media": rated[0]["hash"], "stream": "audio", "track": 1, "start": "1/3", "duration": "1"},
        {"op": "add_clip", "id": "high", "media": rated[1]["hash"], "stream": "audio", "track": 2, "start": "1/2", "source_in": "1/7", "duration": "3/4"}])
    resamplers = {c: v.get("resampler") for c, v in clips(engine.call("project_status", project=P, detail="full")).items()}
    check("both clips name the resampler and the 48 kHz clip names none",
          resamplers["cd"] == resamplers["high"] == placed["ops"][0].get("resampler") != None and resamplers["shot-sound"] is None, resamplers)
    mixed = [engine.call("render_audio", project=P, output="rates.wav", tracks=[1, 2], overwrite=True, clean=clean) for clean in (False, True)]
    check("the resampled mix is the same bits twice", mixed[0]["audio_sha256"] == mixed[1]["audio_sha256"] and mixed[0]["end_sample"] == 96000, mixed[0])
    check("and the bits every platform gives", mixed[0]["audio_sha256"] == RESAMPLED_SHA256, mixed[0]["audio_sha256"])
    quiet = engine.call("edit_apply", project=P, expected_revision=placed["revision"], ops=[{"op": "set_clip_gain", "clip": "cd", "gain_db": -6}], label="Turn one clip down")
    turned = engine.call("render_audio", project=P, output="rates.wav", tracks=[1, 2], overwrite=True)
    check("a clip level changes the mix and shows on the clip", turned["audio_sha256"] != RESAMPLED_SHA256 and clips(engine.call("project_status", project=P, detail="full"))["cd"].get("gain_db") == -6, turned["audio_sha256"])
    loud = engine.call("edit_undo", project=P, expected_revision=quiet["revision"])
    check("undo puts the level back", engine.call("render_audio", project=P, output="rates.wav", tracks=[1, 2], overwrite=True)["audio_sha256"] == RESAMPLED_SHA256)
    undo_move = engine.call("edit_undo", project=P, expected_revision=loud["revision"])
    check("undo takes both sounds off the timeline", undo_move["state_hash"] == added["state_hash"], undo_move)

    # 7. One more edit, then stop the server by closing its input.
    final = engine.call("edit_apply", project=P, expected_revision=undo_move["revision"], ops=both({"op": "trim_clip", "edge": "end", "to": "3/2"}), label="Shorten the shot")
    before = engine.call("project_status", project=P, detail="full")
    last_frame = engine.call("render_png", project=P, output="frame-last.png", frame=30)
    check("the server exits cleanly when its input closes", engine.close() == 0)

    # 8. A new process reads the same project.
    engine = Engine(server, root)
    after = engine.call("project_status", project=P, detail="full")
    check("the project reopens at the same revision and state", (after["revision"], after["state_hash"]) == (final["revision"], final["state_hash"]) == (before["revision"], before["state_hash"]), (after["revision"], after["state_hash"]))
    check("its clips are as they were left", clips(after) == clips(before))
    replay = engine.call("project_replay", project=P)
    check("the whole history replays and verifies", replay["revisions_verified"] == final["revision"] + 1 and replay["state_hash"] == final["state_hash"], replay.get("revisions_verified"))
    history = engine.call("history_list", project=P)
    check("the history lists every revision with its label", [r.get("label") for r in history["revisions"]][1:6] == ["Place the shot with its sound", "Faders down", None, "Move the shot half a second later", "Trim six frames off each end"], [r.get("label") for r in history["revisions"]])
    reopened = engine.call("render_png", project=P, output="frame-reopened.png", frame=30)
    check("the reopened project draws the same frame", sha256(reopened["path"]) == sha256(last_frame["path"]))

    # 9. Refusals a client will meet. Each leaves the project as it was.
    body, failed = engine.attempt("edit_apply", project=P, expected_revision=1, ops=both({"op": "move_clip", "delta_frames": 1}))
    check("a stale revision is refused and names the head", failed and body["error"]["code"] == "stale_revision" and body["error"]["head_revision"] == final["revision"], body)
    body, failed = engine.attempt("render_png", project=P, output=str(root.parent / "escape.png"), frame=0)
    copy = engine.call("project_export", project=P, output="Handoff")
    status = engine.call("project_status", project="Handoff/Handoff.toma", detail="full")
    check("an editable copy holds the same edit and its own media", status["state_hash"] == final["state_hash"] and copy["left_out"] == [] and all(m["path"].startswith("Handoff/media/") for m in status["media"]), (copy, status["media"]))
    drawn = engine.call("render_png", project="Handoff/Handoff.toma", output="handoff.png", frame=30, clean=True)
    check("and draws the same frame", sha256(drawn["path"]) == sha256(last_frame["path"]))
    check("an output outside the workspace is refused", failed and body["error"]["code"] == "unsafe_path", body)
    body, failed = engine.attempt("edit_apply", project=P, expected_revision=final["revision"], ops=both({"op": "trim_clip", "edge": "end", "to": 9}))
    check("a trim past the end of the source is refused whole", failed and body["error"]["code"] == "invalid_op" and "Nothing was committed" in body["error"]["message"], body)
    check("and nothing changed", engine.call("project_status", project=P)["state_hash"] == final["state_hash"])
    check("the server exits cleanly again", engine.close() == 0)

    print(f"\n{check.count - check.failed} of {check.count} checks passed; workspace {root}", flush=True)
    if check.failed:
        sys.exit(1)
    if not args.keep:
        shutil.rmtree(root)
        print("workspace removed (pass --keep to look at it)")


if __name__ == "__main__":
    main()
