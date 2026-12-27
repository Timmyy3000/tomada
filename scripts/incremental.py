#!/usr/bin/env python3
"""Drive the M2c story against a real tomada-mcp process and time it, using
nothing but MCP over stdio. Standard library only; needs ffmpeg on PATH.

    cargo build --release --examples
    python3 scripts/incremental.py --server target/release/tomada-mcp \\
        --make-media target/release/examples/make_media --root out/incremental

The root must not exist yet. It receives a generated plate, the public font
and SVG fixtures, the project file, the frame cache and the renders.

The sequence is two shots cut from one plate. A headline lands in the first
shot out of a blur while a rule is drawn under it; a second, blurred line
sits in the second shot; a small caption stays over everything. The story:

  1. render the sequence with an empty cache, then again with a full one,
     then without the cache, and compare the three;
  2. change the wording in the second shot and render: the first shot must
     come from the cache and only the second line's frames be drawn;
  3. have the engine check that render against a clean one;
  4. seek to single frames, cold, warm and clean;
  5. restart the server and render again;
  6. render the first revision again, as an undo would;
  7. time a short range clean with no blur, the authored blur and a wide one.

It prints the times and what each render reused as JSON. The times are for
this machine and this adapter only.
"""
import argparse, json, pathlib, shutil, subprocess, sys, time

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from demo import HERE, Mcp

FPS = 30
P = "incremental.toma"


def frames(n):
    return f"{n}/{FPS}"


def track(amount, start, duration, ease="linear", stagger=0):
    return {"amount": amount, "start": frames(start), "duration": frames(duration), "stagger": frames(stagger), "ease": ease}


def title_motion(span, blur):
    first, end = span
    motion = {
        "start": frames(first), "duration": frames(end - first),
        "depth": {"base": 1200, "tracks": [track(-1200, 0, 24, {"out": 3}, stagger=4)]},
        "opacity": {"base": 0, "tracks": [track(1, 0, 24, stagger=4)]},
        "squash": {"base": 1, "tracks": [track(-0.32, 24, 18, {"wobble": {"cycles": 1}}, stagger=4)]},
        "projection": {"vanish_x": 960, "vanish_y": 540, "focal": 1000},
    }
    if blur is not None:
        motion["blur"] = blur
    return motion


def timed(mcp, tool, **arguments):
    t0 = time.monotonic()
    result = mcp.call(tool, **arguments)
    return result, round(time.monotonic() - t0, 2)


def covers(ranges, first, end):
    return any(a <= first and end <= b for a, b in ranges)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--make-media", required=True, help="the built make_media example")
    ap.add_argument("--root", required=True)
    ap.add_argument("--width", type=int, default=1920)
    ap.add_argument("--height", type=int, default=1080)
    ap.add_argument("--shot-frames", type=int, default=90, help="length of each of the two shots")
    args = ap.parse_args()
    root = pathlib.Path(args.root)
    root.mkdir(parents=True)  # fails if it exists
    width, height, shot = args.width, args.height, args.shot_frames
    total = 2 * shot
    seconds = -(-total // FPS)
    one, two = (15, shot - 15), (shot + 15, total - 15)  # where the layers of each shot are on screen
    scale = height / 1080
    subprocess.run([args.make_media, str(root), "plate", str(width), str(height), str(seconds)], check=True, stdout=subprocess.DEVNULL)
    shutil.copy(HERE / "fixtures/fonts/Inter-Bold.otf", root / "title.otf")
    shutil.copy(HERE / "fixtures/underline.svg", root / "underline.svg")

    clock = time.monotonic()
    mcp = Mcp(args.server, str(root), cache=True)
    mcp.call("project_create", project=P, width=width, height=height, frame_rate=FPS)
    plate = mcp.call("media_import", project=P, path="plate.mp4")["hash"]
    font = mcp.call("asset_import", project=P, path="title.otf", kind="font")["hash"]
    rule = mcp.call("asset_import", project=P, path="underline.svg", kind="svg")["hash"]
    authored = {"base": 24 * scale, "tracks": [track(-24 * scale, 0, 30)]}
    ops = [
        {"op": "add_clip", "id": "one", "media": plate, "stream": "video", "track": 0, "start": 0, "source_in": 0, "duration": frames(shot)},
        {"op": "add_clip", "id": "two", "media": plate, "stream": "video", "track": 1, "start": frames(shot), "source_in": frames(shot), "duration": frames(shot)},
        {"op": "add_clip", "id": "tone", "media": plate, "stream": "audio", "start": 0, "duration": frames(total)},
        {"op": "add_vector", "id": "rule", "svg": rule, "x": 0, "y": 0, "scale": scale,
         "motion": {"start": frames(one[0]), "duration": frames(one[1] - one[0]), "trim": {"base": 0, "tracks": [track(1, 20, 30)]}}},
        {"op": "add_text", "id": "title", "text": "MOTION", "font": font, "size_px": 176 * scale, "x": width / 2, "y": 600 * scale, "align": "center",
         "motion": title_motion(one, authored)},
        {"op": "add_text", "id": "second", "text": "SECOND", "font": font, "size_px": 150 * scale, "x": width / 2, "y": 560 * scale, "align": "center", "color": "#ffd166",
         "motion": {"start": frames(two[0]), "duration": frames(two[1] - two[0]), "blur": {"base": 3 * scale}, "tracking": {"base": 0, "tracks": [track(20 * scale, 0, 40)]}}},
        {"op": "add_text", "id": "caption", "text": "TOMADA", "font": font, "size_px": 40 * scale, "x": 72 * scale, "y": 1010 * scale, "opacity": 0.6},
    ]
    first = mcp.call("edit_apply", project=P, expected_revision=0, label="two shots", ops=ops)["revision"]

    # 1. Empty cache, full cache, no cache.
    cold, cold_s = timed(mcp, "render_range", project=P, minutes=0, revision=first, output="cold.mkv", frame_hashes=True)
    after_cold = mcp.call("cache_status")
    warm, warm_s = timed(mcp, "render_range", project=P, minutes=0, revision=first, output="warm.mkv", frame_hashes=True)
    clean, clean_s = timed(mcp, "render_range", project=P, minutes=0, revision=first, output="clean.mkv", frame_hashes=True, clean=True)
    assert cold["reuse"]["mode"] == "incremental" and clean["reuse"]["mode"] == "clean"
    assert cold["frame_hashes"] == warm["frame_hashes"] == clean["frame_hashes"], "cached frames are the frames a clean render draws"
    assert cold["file_sha256"] == warm["file_sha256"] == clean["file_sha256"] and cold["audio_sha256"] == clean["audio_sha256"]
    assert warm["reuse"]["rendered"] == 0 and warm["reuse"]["reused"] == total, warm["reuse"]
    assert clean["reuse"]["reused"] == 0 and mcp.call("cache_status")["bytes"] == after_cold["bytes"], "a clean render leaves the cache alone"

    # 2. An edit in the second shot.
    second = mcp.call("edit_apply", project=P, expected_revision=first, label="SECOND becomes SECONDS",
                      ops=[{"op": "edit_text", "id": "second", "start": 6, "end": 6, "text": "S"}])["revision"]
    edited, edited_s = timed(mcp, "render_range", project=P, minutes=0, revision=second, output="edited.mkv", frame_hashes=True)
    assert edited["reuse"]["rendered_frames"] == [list(two)], edited["reuse"]
    assert covers(edited["reuse"]["reused_frames"], 0, shot), "the first shot came from the cache"
    changed = [k for k in range(total) if edited["frame_hashes"][k] != cold["frame_hashes"][k]]
    assert changed == list(range(*two)), "only the frames that show the second line changed"
    assert edited["audio_sha256"] == cold["audio_sha256"]

    # 3. The engine checks that render against a clean one.
    verified, verify_s = timed(mcp, "render_verify", project=P, revision=second)
    assert verified["identical"] and verified["mismatched_frames"] == [] and verified["reuse"]["rendered"] == 0

    # 4. Seeks. A frame of a third revision is new to the cache; the same frame again is not.
    third = mcp.call("edit_apply", project=P, expected_revision=second, label="recolour the headline",
                     ops=[{"op": "update_text", "id": "title", "color": "#90eed1"}])["revision"]
    seek = one[0] + 40
    _, seek_cold_s = timed(mcp, "render_png", project=P, revision=third, frame=seek, output="seek-cold.png")
    again, seek_warm_s = timed(mcp, "render_png", project=P, revision=third, frame=seek, output="seek-warm.png")
    plain, seek_clean_s = timed(mcp, "render_png", project=P, revision=third, frame=seek, output="seek-clean.png", clean=True)
    assert again["reuse"]["reused"] == 1 and again["pixels_sha256"] == plain["pixels_sha256"]
    late, seek_late_warm_s = timed(mcp, "render_png", project=P, revision=third, frame=total - 20, output="seek-late-warm.png")
    _, seek_late_clean_s = timed(mcp, "render_png", project=P, revision=third, frame=total - 20, output="seek-late-clean.png", clean=True)
    assert late["reuse"]["reused"] == 1, "the second shot of the third revision is the second revision's"
    before_restart = mcp.call("cache_status")
    mcp.close()

    # 5. A new process finds the same frames.
    mcp = Mcp(args.server, str(root), cache=True)
    restarted, restarted_s = timed(mcp, "render_range", project=P, minutes=0, revision=second, output="restarted.mkv", frame_hashes=True)
    assert restarted["reuse"]["rendered"] == 0 and restarted["file_sha256"] == edited["file_sha256"]
    # 6. Back to the first revision, as an undo would go.
    undone, undone_s = timed(mcp, "render_range", project=P, minutes=0, revision=first, output="undone.mkv")
    assert undone["reuse"]["rendered"] == 0 and undone["file_sha256"] == cold["file_sha256"]

    # 7. What blur costs: the same ten frames drawn clean with no blur, the authored one and a wide one.
    span = dict(start=frames(one[0] + 2), end=frames(one[0] + 12))
    blur_s, tip = {}, third
    for name, blur in (("none", None), ("authored", authored), ("wide", {"base": 48 * scale})):
        tip = mcp.call("edit_apply", project=P, expected_revision=tip, label=f"blur: {name}",
                       ops=[{"op": "set_motion", "layer": "title", "motion": title_motion(one, blur)}])["revision"]
        _, blur_s[name] = timed(mcp, "render_range", project=P, minutes=0, revision=tip, output=f"blur-{name}.mkv", clean=True, **span)
    status = mcp.call("cache_status")
    replay = mcp.call("project_replay", project=P)
    mcp.close()

    per = lambda s: round(1000 * s / total, 1)
    print(json.dumps({
        "server": mcp.server,
        "adapter": cold["adapter"],
        "canvas": [width, height],
        "frames": total,
        "full_render_seconds": {"empty_cache": cold_s, "full_cache": warm_s, "no_cache": clean_s, "after_edit_in_second_shot": edited_s,
                                "after_restart": restarted_s, "first_revision_again": undone_s, "verify_incremental_and_clean": verify_s},
        "full_render_ms_per_frame": {"empty_cache": per(cold_s), "full_cache": per(warm_s), "no_cache": per(clean_s)},
        "edit_in_second_shot": {"rendered_frames": edited["reuse"]["rendered_frames"], "reused_frames": edited["reuse"]["reused_frames"],
                                "frames_whose_pixels_changed": [changed[0], changed[-1] + 1]},
        "seek_seconds": {f"frame_{seek}": {"new": seek_cold_s, "cached": seek_warm_s, "no_cache": seek_clean_s},
                         f"frame_{total - 20}": {"cached": seek_late_warm_s, "no_cache": seek_late_clean_s}},
        "ten_frames_no_cache_seconds_by_blur": blur_s,
        "cache_after_first_render": {k: after_cold[k] for k in ("entries", "bytes")},
        "cache_bytes_per_frame": round(after_cold["bytes"] / max(1, after_cold["entries"])),
        "cache_before_restart": {k: before_restart[k] for k in ("entries", "bytes", "hits", "misses", "stored", "evicted", "rejected")},
        "cache_at_end": {k: status[k] for k in ("entries", "bytes", "max_bytes", "hits", "misses", "stored", "evicted", "rejected")},
        "revisions_verified": replay["revisions_verified"],
        "seconds": round(time.monotonic() - clock, 1),
        "root": str(root.resolve()),
    }, indent=2))


if __name__ == "__main__":
    main()
