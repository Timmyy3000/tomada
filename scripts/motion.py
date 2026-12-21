#!/usr/bin/env python3
"""Drive the M2b story against a real tomada-mcp process, using nothing but
MCP over stdio. Standard library only; needs ffmpeg and ffprobe on PATH.

    cargo build --examples
    python3 scripts/motion.py --server target/debug/tomada-mcp \\
        --make-media target/debug/examples/make_media --root out/motion

The root must not exist yet. It receives a generated ten-second plate, the
public font and SVG fixtures, the project file, the sequence with each of
two headlines as lossless .mkv and viewable .mp4, and a few stills.

The sequence: a headline lands letter by letter out of depth, each letter
squashing as it lands; a rule is drawn under it; the letters track apart;
then the camera zooms into the first O until the whole frame is inside its
opening. The headline is then changed from MOTION to MOTIONLAB and the same
motion plays over the longer line, the camera still on the same O.

--plate FILE uses an existing video as the background instead of generating
one, and --font FILE another font; both are copied into the root.
"""
import argparse, json, pathlib, shutil, subprocess, sys, time

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from demo import HERE, Mcp

FPS = 30
TITLE_FRAMES = (30, 240)  # the headline and the rule are on screen for frames [30, 240)
HEADLINES = ("MOTION", "MOTIONLAB")


def frames(n):
    """n frames at 30 fps as exact seconds, the way the contract takes time."""
    return f"{n}/{FPS}"


def track(amount, start, duration, ease, stagger=0):
    return {"amount": amount, "start": frames(start), "duration": frames(duration), "stagger": frames(stagger), "ease": ease}


def title_motion():
    """The headline's motion. Times are frames at 30 fps on the motion's own clock."""
    first, end = TITLE_FRAMES
    return {
        "start": frames(first), "duration": frames(end - first),
        # Each letter starts 1200 px behind the picture and lands over 24 frames, 4 frames after the one before.
        "depth": {"base": 1200, "tracks": [track(-1200, 0, 24, {"out": 3}, stagger=4)]},
        "opacity": {"base": 0, "tracks": [track(1, 0, 24, "linear", stagger=4)]},
        # On landing it dips to 68% of its height and springs back.
        "squash": {"base": 1, "tracks": [track(-0.32, 24, 18, {"wobble": {"cycles": 1}}, stagger=4)]},
        # The line then opens up by 24 px between letters.
        "tracking": {"base": 0, "tracks": [track(24, 66, 45, "linear")]},
        "projection": {"vanish_x": 960, "vanish_y": 540, "focal": 1000},
        # And the camera goes into the O, by name, so it stays on that letter when the wording changes.
        "camera": {"scale": {"base": 1, "tracks": [track(60, 144, 65, {"in": 3})]}, "target": {"range": "o"}},
    }


def rule_motion():
    first, end = TITLE_FRAMES
    return {"start": frames(first), "duration": frames(end - first), "trim": {"base": 0, "tracks": [track(1, 60, 45, "linear")]}}


def sequence_ops(plate, font, rule, seconds=10):
    """The first revision: the plate, a fixed caption, the rule and the headline MOTION."""
    return [
        {"op": "add_clip", "id": "plate", "media": plate, "stream": "video", "start": 0, "duration": seconds},
        {"op": "add_clip", "id": "tone", "media": plate, "stream": "audio", "start": 0, "duration": seconds},
        {"op": "add_vector", "id": "rule", "svg": rule, "x": 0, "y": 0, "scale": 1, "motion": rule_motion()},
        {"op": "add_text", "id": "title", "text": HEADLINES[0], "font": font, "size_px": 176, "x": 960, "y": 600, "align": "center",
         "ranges": [{"id": "o", "start": 1, "end": 2}], "motion": title_motion()},
        {"op": "add_text", "id": "caption", "text": "TOMADA", "font": font, "size_px": 40, "x": 72, "y": 1010},
    ]


def contains(outer, inner):
    return outer["x0"] <= inner[0] and outer["y0"] <= inner[1] and outer["x1"] >= inner[2] and outer["y1"] >= inner[3]


def through_the_o(mcp, p, revision, width, height, first=150):
    """The first frame at which the whole canvas is inside the opening of the
    camera's letter: the letter's outline box holds the canvas, and the layer
    leaves no ink in the frame. It must then stay that way while on screen."""
    found, seen = None, []
    for k in range(first, TITLE_FRAMES[1]):
        at = mcp.call("layer_inspect", project=p, layer="title", revision=revision, frame=k)
        m = at["motion"]
        target = m["clusters"][m["camera_target"]]
        inside = at["ink_pixels"] == 0 and contains(target["outline_bounds"], (0, 0, width, height))
        seen.append({"frame": k, "camera_scale": m["camera_scale"], "ink_pixels": at["ink_pixels"]})
        if inside and found is None:
            found = k
        assert not (found is not None and not inside), f"revision {revision}: ink came back into frame {k} after the camera went through at {found}"
        assert m["visible"] and target["text"] == "O"
        centre = m["camera_centre"]
        box = target["outline_bounds"]
        assert abs((box["x0"] + box["x1"]) / 2 - centre[0]) < 1e-6 and abs((box["y0"] + box["y1"]) / 2 - centre[1]) < 1e-6, "the O stays centred on the camera"
    assert found is not None, f"revision {revision}: the camera never got through the O"
    return found, seen


def shuffled(items, seed):
    """A fixed shuffle: the same order on every run and every machine."""
    items, state = list(items), seed
    for i in range(len(items) - 1, 0, -1):
        state = (state * 6364136223846793005 + 1442695040888963407) % (1 << 64)
        j = (state >> 33) % (i + 1)
        items[i], items[j] = items[j], items[i]
    return items


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--make-media", help="the built make_media example; needed unless --plate is given")
    ap.add_argument("--root", required=True)
    ap.add_argument("--plate", help="an existing 1920x1080, 30 fps, ten-second video to use as the background")
    ap.add_argument("--font", default=str(HERE / "fixtures/fonts/Inter-Bold.otf"))
    ap.add_argument("--seeks", type=int, default=24, help="how many out-of-order single frames to check per headline")
    args = ap.parse_args()
    root = pathlib.Path(args.root)
    root.mkdir(parents=True)  # fails if it exists: the demo never writes into an existing directory
    width, height, seconds = 1920, 1080, 10
    if args.plate:
        plate_name = "plate" + pathlib.Path(args.plate).suffix
        shutil.copy(args.plate, root / plate_name)
    else:
        if not args.make_media:
            sys.exit("give --make-media (the built example) or --plate (an existing video)")
        plate_name = "plate.mp4"
        subprocess.run([args.make_media, str(root), "plate", str(width), str(height), str(seconds)], check=True, stdout=subprocess.DEVNULL)
    shutil.copy(args.font, root / "title.otf")
    shutil.copy(HERE / "fixtures/underline.svg", root / "underline.svg")

    clock = time.monotonic()
    mcp = Mcp(args.server, str(root))
    p = "motion.toma"
    mcp.call("project_create", project=p, width=width, height=height, frame_rate=FPS)
    plate = mcp.call("media_import", project=p, path=plate_name)
    font = mcp.call("asset_import", project=p, path="title.otf", kind="font")["hash"]
    rule = mcp.call("asset_import", project=p, path="underline.svg", kind="svg")["hash"]
    has_audio = "audio" in plate
    ops = [op for op in sequence_ops(plate["hash"], font, rule, seconds) if has_audio or op.get("stream") != "audio"]

    # 1. The whole sequence is one edit. 2. The headline changes by inserting three letters.
    first = mcp.call("edit_apply", project=p, expected_revision=0, batch_id="sequence", label="headline lands, rule draws, camera goes through the O", ops=ops)
    second = mcp.call("edit_apply", project=p, expected_revision=first["revision"], batch_id="longer-headline", label="MOTION becomes MOTIONLAB",
                      ops=[{"op": "edit_text", "id": "title", "start": 6, "end": 6, "text": "LAB"}])
    revisions = dict(zip(HEADLINES, (first["revision"], second["revision"])))
    status = mcp.call("project_status", project=p, detail="full")
    title = next(l for l in status["state"]["layers"] if l["id"] == "title")
    assert title["text"] == HEADLINES[1] and title["ranges"] == [{"id": "o", "start": 1, "end": 2}] and title["motion"]["camera"]["target"] == {"range": "o"}

    # Complete renders of both headlines, with a hash for every frame.
    renders, timing = {}, {}
    for name, revision in revisions.items():
        t0 = time.monotonic()
        renders[name] = mcp.call("render_range", project=p, revision=revision, output=f"{name.lower()}.mkv", frame_hashes=True)
        timing[name] = round(time.monotonic() - t0, 1)
        mcp.call("render_range", project=p, revision=revision, output=f"{name.lower()}.mp4")
        assert (renders[name]["first_frame"], renders[name]["end_frame"]) == (0, seconds * FPS)
    hashes = {name: r["frame_hashes"] for name, r in renders.items()}
    a, b = (hashes[name] for name in HEADLINES)
    differing = [k for k in range(seconds * FPS) if a[k] != b[k]]
    assert all(TITLE_FRAMES[0] <= k < TITLE_FRAMES[1] for k in differing), "the two headlines differ only while the headline is on screen"
    assert renders[HEADLINES[0]]["audio_sha256"] == renders[HEADLINES[1]]["audio_sha256"], "a change of wording leaves the sound alone"
    for name in HEADLINES:
        moving = hashes[name][TITLE_FRAMES[0]:TITLE_FRAMES[1]]
        # The generated plate changes on every frame. Another plate may hold still while the headline rests.
        assert args.plate or len(set(moving)) == len(moving), "every frame of the motion is its own picture"
        assert len(set(moving[:100])) == 100, "the landing, the rule and the tracking change every frame"

    # Seeks: single frames in a fixed shuffled order, alternating headlines, must be the frames that played.
    key = [0, 29, 30, 31, 54, 66, 100, 150, 174, 200, 228, 239, 240, 299]
    order = shuffled(key + [k for k in shuffled(range(seconds * FPS), 20261219) if k not in key][:max(0, args.seeks - len(key))], 7)
    seeks = []
    for step, k in enumerate(order):
        for name in (HEADLINES if step % 2 == 0 else HEADLINES[::-1]):
            still = mcp.call("render_png", project=p, revision=revisions[name], frame=k, output=f"seek-{name.lower()}-{k:03}.png")
            assert still["pixels_sha256"] == hashes[name][k], f"{name} frame {k}: a seek gave a different picture from playback"
            seeks.append(k)
    # A part of the range rendered alone holds the same frames.
    part = mcp.call("render_range", project=p, revision=revisions[HEADLINES[1]], output="part.mkv", start=frames(140), end=frames(180), frame_hashes=True)
    assert part["frame_hashes"] == b[140:180]

    # The camera goes through the O in both headlines.
    through = {}
    for name, revision in revisions.items():
        through[name], _ = through_the_o(mcp, p, revision, width, height)
    resting = {name: mcp.call("layer_inspect", project=p, layer="title", revision=revision, frame=150) for name, revision in revisions.items()}
    for name, at in resting.items():
        m = at["motion"]
        assert m["camera_scale"] == 1 and m["tracking_px"] == 24 and not at["clipped"]
        assert all((c["depth"], c["opacity"], c["squash"], c["perspective"]) == (0, 1, 1, 1) for c in m["clusters"]), "at frame 150 every letter is at rest"
        assert "".join(c["text"] for c in m["clusters"]) == name
    replay = mcp.call("project_replay", project=p)
    mcp.close()

    # A new server process plays the same bytes and seeks to the same frames, in the opposite order.
    mcp = Mcp(args.server, str(root))
    again = mcp.call("render_range", project=p, revision=revisions[HEADLINES[1]], output="motionlab-after-restart.mkv", frame_hashes=True)
    assert again["frame_hashes"] == b and again["file_sha256"] == renders[HEADLINES[1]]["file_sha256"], "same revision, same bytes after a restart"
    for k in order[::-1][:6]:
        still = mcp.call("render_png", project=p, revision=revisions[HEADLINES[0]], frame=k, output=f"restart-{k:03}.png")
        assert still["pixels_sha256"] == a[k]
    fingerprints = [mcp.call("layer_inspect", project=p, layer="title", revision=revisions[HEADLINES[0]], frame=k)["motion"]["fingerprint"] for k in (200, 60, 200)]
    assert fingerprints[0] == fingerprints[2] != fingerprints[1]
    mcp.close()

    print(json.dumps({
        "server": mcp.server,
        "adapter": renders[HEADLINES[0]]["adapter"],
        "revisions": revisions,
        "revisions_verified": replay["revisions_verified"],
        "renders": {name: {k: r[k] for k in ("path", "revision", "first_frame", "end_frame", "frames_sha256", "audio_sha256", "file_sha256")} for name, r in renders.items()},
        "render_seconds": timing,
        "frames_that_differ_between_headlines": [differing[0], differing[-1] + 1] if differing else None,
        "seeks_checked": {"per_headline": len(order), "order": order},
        "whole_frame_inside_the_o_from_frame": through,
        "resting_ink_at_frame_150": {name: at["ink_bounds"] for name, at in resting.items()},
        "seconds": round(time.monotonic() - clock, 1),
        "root": str(root.resolve()),
    }, indent=2))


if __name__ == "__main__":
    main()
